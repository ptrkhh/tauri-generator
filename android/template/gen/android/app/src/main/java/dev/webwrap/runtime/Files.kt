package dev.webwrap.runtime

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.CookieManager
import android.webkit.WebView
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.security.SecureRandom
import java.util.concurrent.Executors

/**
 * Files opened with the app (VIEW and SEND, or the picker) and saved back
 * through the content resolver (G4). Only main frames on the trusted origins
 * reach it, through the injected `__webwrap` object: a WebMessageListener,
 * so other origins and Photopea's frame never see it. Bytes cross as
 * ArrayBuffer chunks, each acknowledged, both ways; android-bridge.js makes
 * this look like WebView2's chrome.webview to photopea.js and generic.js.
 * The page's downloads come here too, as saves with no file (DOWNLOAD).
 *
 * A save is staged in the cache first, so the original is truncated only
 * once every byte has arrived, and the staged copy outlives a failed write.
 * State lives on the UI thread. Providers can block (a cloud file
 * downloading), so every resolver call runs on a worker: one for reads, one
 * for writes, so a slow read never stalls a save.
 */
class Files(private val activity: Activity) {
  private class Token(val uri: Uri, val name: String, val size: Long)
  private class Incoming(val token: String) {
    var stream: InputStream? = null
  }
  private class Save(
    val id: Int,
    val token: String,
    val name: String,
    val size: Long,
    val staged: File,
    val page: JavaScriptReplyProxy,
  ) {
    val out = FileOutputStream(staged)
    var written = 0L
    var failed = false
    /** Its bytes are being written to their destination: let that finish. */
    var writing = false
    var done = false
    var dialog: AlertDialog? = null
  }

  private val tokens = HashMap<String, Token>()
  /** Tokens received but not yet delivered, in order. */
  private val waiting = ArrayDeque<String>()
  private var enabled = false
  private var origins = emptySet<String>()
  private var mode = ""
  /** The trusted page that said it is ready, and so takes files. */
  private var page: JavaScriptReplyProxy? = null
  private var incoming: Incoming? = null
  private var save: Save? = null
  /** The save whose Save a copy picker is open. */
  private var picking: Save? = null
  private var saves = 0
  private val reader = Executors.newSingleThreadExecutor()
  private val writer = Executors.newSingleThreadExecutor()
  private val random = SecureRandom()

  /**
   * Turn files on for main frames on `origins`, which get `script` first.
   * Frames on `frames` (Photopea's, in the shell page) get it too, only to
   * hand their downloads to the page; they never reach this class.
   */
  fun enable(webView: WebView, script: String, origins: List<String>, frames: List<String>, mode: String) {
    if (enabled) return
    if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) ||
      !WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT) ||
      !WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_ARRAY_BUFFER)
    ) {
      log("files-off this WebView is too old")
      return
    }
    enabled = true
    this.origins = origins.toSet()
    this.mode = mode
    // Photopea runs in the shell's frame, a third party to tauri.localhost:
    // its sign-in and settings need its cookies.
    if (mode == "photopea") CookieManager.getInstance().setAcceptThirdPartyCookies(webView, true)
    WebViewCompat.addDocumentStartJavaScript(webView, script, this.origins + frames)
    WebViewCompat.addWebMessageListener(webView, "__webwrap", this.origins) { _, message, origin, main, reply ->
      if (main && "${origin.scheme}://${origin.authority}" in this.origins) onMessage(message, reply)
    }
    log("files-on $mode")
  }

  /**
   * The top level left the trusted origins (gate 8, as D1): pending
   * deliveries are cancelled and every token is revoked. A file received
   * from now on waits for a trusted page.
   */
  fun revoke() {
    closeIncoming()
    waiting.clear()
    tokens.clear()
    page = null
    save?.let { if (!it.writing) finish(it, false) }
    log("files-revoked")
  }

  /** The trusted page reloaded: its transfer starts again on the next page. */
  private fun drop() {
    incoming?.let { waiting.addFirst(it.token) }
    closeIncoming()
    page = null
    save?.let { if (!it.writing) finish(it, false) }
  }

  private fun closeIncoming() {
    val stream = incoming?.stream
    incoming = null
    if (stream != null) reader.execute { runCatching { stream.close() } }
  }

  fun receive(intent: Intent?) {
    if (intent == null || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
    @Suppress("DEPRECATION")
    val uri: Uri? = when (intent.action) {
      Intent.ACTION_VIEW -> intent.data
      Intent.ACTION_SEND -> intent.getParcelableExtra(Intent.EXTRA_STREAM)
      else -> null
    }
    if (uri != null) add(uri)
  }

  private fun add(uri: Uri) {
    reader.execute {
      var name = uri.lastPathSegment ?: "file"
      var size = -1L
      runCatching {
        activity.contentResolver.query(uri, null, null, null, null)?.use { c ->
          if (c.moveToFirst()) {
            val n = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            if (n >= 0) name = c.getString(n) ?: name
            val s = c.getColumnIndex(OpenableColumns.SIZE)
            if (s >= 0 && !c.isNull(s)) size = c.getLong(s)
          }
        }
      }
      activity.runOnUiThread {
        if (size > MAX_BYTES) return@runOnUiThread alert("Could not open $name", "it is larger than 4 GB")
        val token = ByteArray(16).also(random::nextBytes).joinToString("") { "%02x".format(it) }
        tokens[token] = Token(uri, name, size)
        waiting.addLast(token)
        log("received $name")
        deliver()
      }
    }
  }

  private fun json(vararg pairs: Pair<String, Any?>) = JSONObject(mapOf(*pairs)).toString()

  // ---- Opening: one file at a time, once the page is ready ------------------

  private fun deliver() {
    val page = page ?: return
    if (incoming != null) return
    val token = waiting.removeFirstOrNull() ?: return
    val t = tokens[token] ?: return deliver()
    val now = Incoming(token)
    incoming = now
    reader.execute {
      val opened = runCatching { activity.contentResolver.openInputStream(t.uri) ?: throw IllegalStateException("no stream") }
      activity.runOnUiThread {
        val stream = opened.getOrNull()
        if (incoming !== now) {
          if (stream != null) reader.execute { runCatching { stream.close() } }
          return@runOnUiThread
        }
        if (stream == null) {
          incoming = null
          alert("Could not open ${t.name}", reason(opened.exceptionOrNull()!!))
          return@runOnUiThread deliver()
        }
        now.stream = stream
        page.postMessage(json("type" to "webwrap-file", "token" to token, "name" to t.name, "size" to t.size))
        log("delivered ${t.name}")
        sendChunk(page)
      }
    }
  }

  private fun sendChunk(page: JavaScriptReplyProxy) {
    val now = incoming ?: return
    val stream = now.stream ?: return
    reader.execute {
      val chunk = ByteArray(CHUNK)
      val read = runCatching { fill(stream, chunk) }
      activity.runOnUiThread {
        if (incoming !== now) return@runOnUiThread
        val n = read.getOrDefault(-1)
        if (n > 0) return@runOnUiThread page.postMessage(if (n == CHUNK) chunk else chunk.copyOf(n))
        closeIncoming()
        page.postMessage(json("type" to "webwrap-file-end", "token" to now.token, "ok" to (n == 0)))
        read.exceptionOrNull()?.let { alert("Could not open ${tokens[now.token]?.name}", reason(it)) }
        deliver()
      }
    }
  }

  /** Read until `buffer` is full or the stream ends; the count read. */
  private fun fill(stream: InputStream, buffer: ByteArray): Int {
    var n = 0
    while (n < buffer.size) {
      val r = stream.read(buffer, n, buffer.size - n)
      if (r < 0) break
      n += r
    }
    return n
  }

  private fun onMessage(message: WebMessageCompat, reply: JavaScriptReplyProxy) {
    if (message.type == WebMessageCompat.TYPE_ARRAY_BUFFER) return chunk(message.arrayBuffer, reply)
    val m = runCatching { JSONObject(message.data ?: "") }.getOrNull() ?: return
    val token = m.optString("token")
    when (m.optString("type")) {
      "webwrap-hello" -> drop()
      "webwrap-ready" -> {
        page = reply
        deliver()
      }
      "webwrap-chunk-ack" -> if (incoming?.token == token) sendChunk(reply)
      // The page could not hold the file (android-bridge.js).
      "webwrap-file-abort" -> {
        if (incoming?.token == token) closeIncoming()
        tokens[token]?.let { alert("Could not open ${it.name}", "there is not enough memory for it") }
        deliver()
      }
      "webwrap-opened" -> log("opened ${tokens[token]?.name}")
      "webwrap-pick-file" -> if (mode == "photopea") pick()
      "webwrap-save" -> if (mode == "photopea") begin(token, m.optLong("size"), m.optString("name"), reply)
      // A blob: or data: download the page caught (android-bridge.js).
      "webwrap-download" -> {
        val name = m.optString("name").ifEmpty { "download" }
        log("download $name")
        begin(DOWNLOAD, m.optLong("size"), name, reply)
      }
      "webwrap-save-abort" -> save?.takeIf { it.id == m.optInt("save") && !it.writing }?.let {
        finish(it, false, "there is not enough memory for it")
      }
      "webwrap-save-commit" -> commit(token, m.optInt("save"))
      "webwrap-open-failed" -> log("open-failed")
      "webwrap-file-tier" -> log("tier ${m.optInt("tier")}")
    }
  }

  // ---- Saving ---------------------------------------------------------------

  /** A save's token names its file, unless it is empty (a document with no
   * file yet) or DOWNLOAD: then the user picks where it goes. */
  private fun hasFile(token: String) = token.isNotEmpty() && token != DOWNLOAD

  private fun begin(token: String, size: Long, name: String, reply: JavaScriptReplyProxy) {
    val refuse = { reply.postMessage(json("type" to "webwrap-save-result", "token" to token, "ok" to false)) }
    if ((hasFile(token) && token !in tokens) || size <= 0 || size > MAX_BYTES || save != null) {
      log("save-refused")
      // A save the page asked for reports its own failure; a download has only this.
      if (token == DOWNLOAD) {
        alert("Could not save $name", if (save != null) "another file is still being saved" else "it is empty or larger than 4 GB")
      }
      return refuse()
    }
    val label = tokens[token]?.name ?: name
    save = try {
      Save(++saves, token, label, size, File.createTempFile("save", ".tmp", activity.cacheDir), reply)
    } catch (e: Exception) {
      alert("Could not save $label", reason(e))
      return refuse()
    }
    reply.postMessage(json("type" to "webwrap-save-buffer", "token" to token, "save" to saves, "size" to size))
  }

  private fun chunk(bytes: ByteArray, reply: JavaScriptReplyProxy) {
    val s = save ?: return reply.postMessage(json("type" to "webwrap-save-ack", "ok" to false))
    writer.execute {
      if (!s.failed) {
        s.failed = s.written + bytes.size > s.size || runCatching { s.out.write(bytes) }.isFailure
        s.written += bytes.size
      }
      activity.runOnUiThread { reply.postMessage(json("type" to "webwrap-save-ack", "ok" to !s.failed)) }
    }
  }

  private fun commit(token: String, id: Int) {
    val s = save?.takeIf { it.id == id && it.token == token } ?: return
    writer.execute {
      val closed = runCatching { s.out.close() }
      activity.runOnUiThread {
        if (s.done) return@runOnUiThread
        val t = tokens[s.token]
        when {
          closed.isFailure -> finish(s, false, reason(closed.exceptionOrNull()!!))
          s.failed || s.written != s.size -> finish(s, false, "only ${s.written} of ${s.size} bytes arrived")
          !hasFile(s.token) -> saveAs(s)
          t == null -> finish(s, false, "the file was closed")
          writable(t.uri) -> write(s, t.uri, copy = false)
          else -> offerCopy(s, "${t.name} was opened read-only, so it cannot be saved back.")
        }
      }
    }
  }

  private fun writable(uri: Uri) =
    activity.checkCallingOrSelfUriPermission(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION) ==
      PackageManager.PERMISSION_GRANTED

  private fun offerCopy(s: Save, why: String) {
    s.dialog = dialog(
      AlertDialog.Builder(activity)
        .setTitle("Save a copy?")
        .setMessage("$why Save a copy somewhere else?")
        .setPositiveButton("Save a copy…") { _, _ -> if (!s.done) saveAs(s) }
        .setNegativeButton("Cancel") { _, _ -> finish(s, false) }
        .setOnCancelListener { finish(s, false) },
    ) ?: return finish(s, false)
  }

  private fun saveAs(s: Save) {
    val intent = Intent(Intent.ACTION_CREATE_DOCUMENT)
      .addCategory(Intent.CATEGORY_OPENABLE)
      .setType("application/octet-stream")
      .putExtra(Intent.EXTRA_TITLE, s.name)
    try {
      @Suppress("DEPRECATION")
      activity.startActivityForResult(intent, SAVE_AS)
      picking = s
    } catch (e: ActivityNotFoundException) {
      finish(s, false, "this phone has no app to choose where to save")
    }
  }

  /** Write the staged bytes over `uri`. If the original fails, the staged
   * bytes are offered as a copy: "wt" may already have emptied it. */
  private fun write(s: Save, uri: Uri, copy: Boolean) {
    s.writing = true
    writer.execute {
      val written = runCatching {
        val out = activity.contentResolver.openOutputStream(uri, "wt") ?: throw IllegalStateException("no stream")
        out.use { s.staged.inputStream().use { input -> input.copyTo(it, CHUNK) } }
      }
      activity.runOnUiThread {
        s.writing = false
        val error = written.exceptionOrNull() ?: return@runOnUiThread finish(s, true)
        if (copy || s.done) return@runOnUiThread finish(s, false, reason(error))
        log("write-failed ${s.name}: ${reason(error)}")
        offerCopy(s, "${s.name} could not be saved back (${reason(error)}), and it may now be damaged.")
      }
    }
  }

  /** End the save once. A failure with an `error` is also shown; a cancel is not. */
  private fun finish(s: Save, ok: Boolean, error: String? = null) {
    if (s.done) return
    s.done = true
    if (save === s) save = null
    if (picking === s) picking = null
    s.dialog?.dismiss()
    writer.execute {
      runCatching { s.out.close() }
      s.staged.delete()
    }
    s.page.postMessage(json("type" to "webwrap-save-result", "token" to s.token, "ok" to ok))
    log(if (ok) "saved ${s.name}" else "save-failed ${s.name}: ${error ?: "cancelled"}")
    if (error != null) alert("Could not save ${s.name}", error)
  }

  // ---- The picker and its results -------------------------------------------

  private fun pick() {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
      .addCategory(Intent.CATEGORY_OPENABLE)
      .setType("*/*")
      .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
    try {
      @Suppress("DEPRECATION")
      activity.startActivityForResult(intent, OPEN)
    } catch (e: ActivityNotFoundException) {
      alert("Cannot open files", "this phone has no app to choose a file")
    }
  }

  /** From the activity: false if the request was not this class's. */
  fun onResult(request: Int, result: Int, data: Intent?): Boolean {
    val ok = result == Activity.RESULT_OK && data != null
    when (request) {
      OPEN -> if (ok) {
        val clip = data!!.clipData
        if (clip != null) {
          for (i in 0 until minOf(clip.itemCount, 16)) add(clip.getItemAt(i).uri)
        } else {
          data.data?.let(::add)
        }
      }
      SAVE_AS -> {
        val s = picking ?: return true
        picking = null
        val uri = data?.data
        if (!ok || uri == null || s.done) return true.also { finish(s, false) }
        // Later saves of this document go to the copy.
        if (hasFile(s.token)) tokens[s.token] = Token(uri, s.name, s.size)
        write(s, uri, copy = true)
      }
      else -> return false
    }
    return true
  }

  /** Show `builder`'s dialog unless the activity is going away. */
  private fun dialog(builder: AlertDialog.Builder): AlertDialog? =
    if (activity.isFinishing || activity.isDestroyed) null else builder.show()

  private fun alert(title: String, message: String) {
    log("alert $title: $message")
    dialog(AlertDialog.Builder(activity).setTitle(title).setMessage(message).setPositiveButton("OK", null))
  }

  private fun reason(e: Throwable) = when (e) {
    is SecurityException -> "permission was refused"
    else -> e.message ?: e.toString()
  }

  private fun log(line: String) = Log.i("webwrap", line)

  companion object {
    const val CHUNK = 4 shl 20
    const val MAX_BYTES = 4L shl 30
    const val OPEN = 0x5701
    const val SAVE_AS = 0x5702
    /** The token of a download's save (android-bridge.js). */
    const val DOWNLOAD = "download"
  }
}
