package dev.webwrap.runtime

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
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
 *
 * A save is staged in the cache first, so the original is truncated only
 * once every byte has arrived. Everything but file I/O runs on the UI
 * thread; the I/O runs in order on one worker.
 */
class Files(private val activity: Activity) {
  private class Token(val uri: Uri, val name: String, val size: Long)
  private class Incoming(val token: String, val stream: InputStream)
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
  }

  private val tokens = HashMap<String, Token>()
  /** Tokens received but not yet delivered, in order. */
  private val waiting = ArrayDeque<String>()
  private var origins = emptySet<String>()
  private var mode = ""
  /** The trusted page that said it is ready, and so takes files. */
  private var page: JavaScriptReplyProxy? = null
  private var incoming: Incoming? = null
  private var save: Save? = null
  private var saves = 0
  private val io = Executors.newSingleThreadExecutor()
  private val random = SecureRandom()

  /** Turn files on for main frames on `origins`, which get `script` first. */
  fun enable(webView: WebView, script: String, origins: List<String>, mode: String) {
    val needed = listOf(
      WebViewFeature.WEB_MESSAGE_LISTENER,
      WebViewFeature.DOCUMENT_START_SCRIPT,
      WebViewFeature.WEB_MESSAGE_ARRAY_BUFFER,
    )
    if (!needed.all(WebViewFeature::isFeatureSupported)) {
      log("files-off this WebView is too old")
      return
    }
    this.origins = origins.toSet()
    this.mode = mode
    WebViewCompat.addDocumentStartJavaScript(webView, script, this.origins)
    WebViewCompat.addWebMessageListener(webView, "__webwrap", this.origins) { _, message, origin, main, reply ->
      if (main && "${origin.scheme}://${origin.authority}" in this.origins) onMessage(message, reply)
    }
    log("files-on $mode")
  }

  /** A top-level page on another origin: every delivered file is closed. */
  fun revoke() {
    drop()
    tokens.keys.retainAll(waiting.toSet())
    log("files-revoked")
  }

  /** The page is gone: its transfer waits for the next page, its save ends. */
  private fun drop() {
    incoming?.let {
      waiting.addFirst(it.token)
      io.execute { runCatching { it.stream.close() } }
    }
    incoming = null
    page = null
    save?.let { finish(it, false) }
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
    val token = ByteArray(16).also(random::nextBytes).joinToString("") { "%02x".format(it) }
    tokens[token] = Token(uri, name, size)
    waiting.addLast(token)
    log("received $name")
    deliver()
  }

  private fun json(vararg pairs: Pair<String, Any?>) = JSONObject(mapOf(*pairs)).toString()

  // ---- Opening: one file at a time, once the page is ready ------------------

  private fun deliver() {
    val page = page ?: return
    if (incoming != null) return
    val token = waiting.removeFirstOrNull() ?: return
    val t = tokens[token] ?: return deliver()
    val stream = try {
      activity.contentResolver.openInputStream(t.uri) ?: throw IllegalStateException("no stream")
    } catch (e: Exception) {
      alert("Could not open ${t.name}", reason(e))
      return deliver()
    }
    incoming = Incoming(token, stream)
    page.postMessage(json("type" to "webwrap-file", "token" to token, "name" to t.name, "size" to t.size))
    log("delivered ${t.name}")
    sendChunk(page)
  }

  private fun sendChunk(page: JavaScriptReplyProxy) {
    val now = incoming ?: return
    io.execute {
      val chunk = ByteArray(CHUNK)
      val read = runCatching { fill(now.stream, chunk) }
      activity.runOnUiThread {
        if (incoming !== now) return@runOnUiThread
        val n = read.getOrDefault(-1)
        if (n > 0) return@runOnUiThread page.postMessage(if (n == CHUNK) chunk else chunk.copyOf(n))
        incoming = null
        io.execute { runCatching { now.stream.close() } }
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
      "webwrap-pick-file" -> if (mode == "photopea") pick()
      "webwrap-save" -> if (mode == "photopea") begin(token, m.optLong("size"), m.optString("name"), reply)
      "webwrap-save-commit" -> commit(token, m.optInt("save"))
      "webwrap-open-failed" -> log("open-failed")
      "webwrap-file-tier" -> log("tier ${m.optInt("tier")}")
    }
  }

  // ---- Saving ---------------------------------------------------------------

  /** `token` is empty for a document with no file yet: it is saved as a copy. */
  private fun begin(token: String, size: Long, name: String, reply: JavaScriptReplyProxy) {
    val result = { reply.postMessage(json("type" to "webwrap-save-result", "token" to token, "ok" to false)) }
    if ((token.isNotEmpty() && token !in tokens) || size <= 0 || size > MAX_SAVE || save != null) {
      log("save-refused")
      return result()
    }
    val label = tokens[token]?.name ?: name
    save = try {
      Save(++saves, token, label, size, File.createTempFile("save", ".tmp", activity.cacheDir), reply)
    } catch (e: Exception) {
      alert("Could not save $label", reason(e))
      return result()
    }
    reply.postMessage(json("type" to "webwrap-save-buffer", "token" to token, "save" to saves, "size" to size))
  }

  private fun chunk(bytes: ByteArray, reply: JavaScriptReplyProxy) {
    val s = save ?: return reply.postMessage(json("type" to "webwrap-save-ack", "ok" to false))
    io.execute {
      if (!s.failed) {
        s.failed = s.written + bytes.size > s.size || runCatching { s.out.write(bytes) }.isFailure
        s.written += bytes.size
      }
      activity.runOnUiThread { reply.postMessage(json("type" to "webwrap-save-ack", "ok" to !s.failed)) }
    }
  }

  private fun commit(token: String, id: Int) {
    val s = save?.takeIf { it.id == id && it.token == token } ?: return
    io.execute {
      val closed = runCatching { s.out.close() }
      activity.runOnUiThread {
        if (save !== s) return@runOnUiThread
        val t = tokens[s.token]
        when {
          closed.isFailure -> finish(s, false, reason(closed.exceptionOrNull()!!))
          s.failed || s.written != s.size -> finish(s, false, "only ${s.written} of ${s.size} bytes arrived")
          s.token.isEmpty() -> saveAs(s)
          t == null -> finish(s, false, "the file was closed")
          writable(t.uri) -> write(s, t.uri)
          else -> AlertDialog.Builder(activity)
            .setTitle("Save a copy?")
            .setMessage("${t.name} was opened read-only, so it cannot be saved back. Save a copy somewhere else?")
            .setPositiveButton("Save a copy…") { _, _ -> saveAs(s) }
            .setNegativeButton("Cancel") { _, _ -> finish(s, false) }
            .setOnCancelListener { finish(s, false) }
            .show()
        }
      }
    }
  }

  private fun writable(uri: Uri) =
    activity.checkCallingOrSelfUriPermission(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION) ==
      PackageManager.PERMISSION_GRANTED

  private fun saveAs(s: Save) {
    val intent = Intent(Intent.ACTION_CREATE_DOCUMENT)
      .addCategory(Intent.CATEGORY_OPENABLE)
      .setType("application/octet-stream")
      .putExtra(Intent.EXTRA_TITLE, s.name)
    try {
      @Suppress("DEPRECATION")
      activity.startActivityForResult(intent, SAVE_AS)
    } catch (e: ActivityNotFoundException) {
      finish(s, false, "this phone has no app to choose where to save")
    }
  }

  /** Write the staged bytes over `uri`. */
  private fun write(s: Save, uri: Uri) {
    io.execute {
      val written = runCatching {
        val out = activity.contentResolver.openOutputStream(uri, "wt") ?: throw IllegalStateException("no stream")
        out.use { s.staged.inputStream().use { input -> input.copyTo(it, CHUNK) } }
      }
      activity.runOnUiThread {
        if (save !== s) return@runOnUiThread
        finish(s, written.isSuccess, written.exceptionOrNull()?.let(::reason))
      }
    }
  }

  /** End the save. A failure with an `error` is also shown; a cancel is not. */
  private fun finish(s: Save, ok: Boolean, error: String? = null) {
    save = null
    io.execute {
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
        val s = save ?: return true
        val uri = data?.data
        if (!ok || uri == null) return true.also { finish(s, false) }
        // Later saves of this document go to the copy.
        if (s.token.isNotEmpty()) tokens[s.token] = Token(uri, s.name, s.size)
        write(s, uri)
      }
      else -> return false
    }
    return true
  }

  private fun alert(title: String, message: String) {
    log("alert $title: $message")
    if (!activity.isFinishing) {
      AlertDialog.Builder(activity).setTitle(title).setMessage(message).setPositiveButton("OK", null).show()
    }
  }

  private fun reason(e: Throwable) = when (e) {
    is SecurityException -> "permission was refused"
    else -> e.message ?: e.toString()
  }

  private fun log(line: String) = Log.i("webwrap", line)

  companion object {
    const val CHUNK = 4 shl 20
    const val MAX_SAVE = 4L shl 30
    const val OPEN = 0x5701
    const val SAVE_AS = 0x5702
  }
}
