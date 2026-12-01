package dev.webwrap.probe

// G4 step 1 (docs/superpowers/plans/2026-11-29-android-apk.md): what a file
// manager grants with VIEW and SEND, and how fast a large file crosses the
// WebView each way. It shows the results and logs them as `webwrap-probe`.
//
// Open: the page fetches $ORIGIN/file, answered from shouldInterceptRequest
// with the content resolver's own stream. Save: the page posts the bytes in
// ArrayBuffer chunks through a WebMessageListener, each acknowledged, and
// they go to openOutputStream(uri, "wt").
//
// ponytail: messages are handled on the UI thread, which a spike can afford;
// the runtime moves the writes to a worker.

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Debug
import android.os.SystemClock
import android.provider.DocumentsContract
import android.util.Log
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewAssetLoader
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONObject
import java.io.OutputStream

private const val ORIGIN = "https://appassets.androidplatform.net"

class MainActivity : Activity() {
  private lateinit var web: WebView
  @Volatile private var uri: Uri? = null
  private var report = JSONObject()
  private var out: OutputStream? = null
  private var started = 0L
  private var peakPss = 0L

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    WebView.setWebContentsDebuggingEnabled(true)
    web = WebView(this)
    web.settings.javaScriptEnabled = true
    setContentView(web)
    val assets = WebViewAssetLoader.Builder()
      .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(this))
      .build()
    web.webViewClient = object : WebViewClient() {
      override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
        if (request.url.toString() == "$ORIGIN/file") file() else assets.shouldInterceptRequest(request.url)
    }
    if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
      WebViewCompat.addWebMessageListener(web, "probe", setOf(ORIGIN)) { _, message, _, _, reply ->
        reply.postMessage(handle(message))
      }
    }
    receive(intent)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    receive(intent)
  }

  private fun granted(u: Uri, mode: Int) =
    checkCallingOrSelfUriPermission(u, mode) == PackageManager.PERMISSION_GRANTED

  private fun receive(intent: Intent) {
    @Suppress("DEPRECATION")
    val u: Uri? = when (intent.action) {
      Intent.ACTION_VIEW -> intent.data
      Intent.ACTION_SEND -> intent.getParcelableExtra(Intent.EXTRA_STREAM)
      else -> null
    }
    uri = u
    report = JSONObject()
      .put("device", "${Build.MANUFACTURER} ${Build.MODEL}, API ${Build.VERSION.SDK_INT}")
      .put("webview", WebViewCompat.getCurrentWebViewPackage(this)?.versionName)
      .put("listener", WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER))
      .put("arrayBuffer", WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_ARRAY_BUFFER))
      .put("action", intent.action)
      .put("from", referrer?.toString())
    if (u != null) {
      val f = intent.flags
      report.put("uri", u.toString())
        .put("intentType", intent.type)
        .put("resolverType", runCatching { contentResolver.getType(u) }.getOrNull())
        .put("flagRead", f and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
        .put("flagWrite", f and Intent.FLAG_GRANT_WRITE_URI_PERMISSION != 0)
        .put("flagPersistable", f and Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION != 0)
        .put("canRead", granted(u, Intent.FLAG_GRANT_READ_URI_PERMISSION))
        .put("canWrite", granted(u, Intent.FLAG_GRANT_WRITE_URI_PERMISSION))
        .put("document", DocumentsContract.isDocumentUri(this, u))
      // Every column the provider offers: name, size, and a document's flags.
      val columns = JSONObject()
      runCatching {
        contentResolver.query(u, null, null, null, null)?.use { c ->
          if (c.moveToFirst()) {
            for (i in 0 until c.columnCount) {
              columns.put(c.getColumnName(i), runCatching { c.getString(i) }.getOrNull())
            }
          }
        }
      }.onFailure { columns.put("error", it.toString()) }
      report.put("columns", columns)
        .put("autorun", columns.optString("_display_name").startsWith("probe-autorun"))
    }
    Log.i("webwrap-probe", "intent $report")
    web.loadUrl("$ORIGIN/assets/probe.html")
  }

  private fun file(): WebResourceResponse {
    val u = uri ?: return WebResourceResponse("text/plain", "utf-8", 404, "No file", emptyMap(), null)
    return try {
      WebResourceResponse("application/octet-stream", null, 200, "OK", emptyMap(), contentResolver.openInputStream(u))
    } catch (e: Exception) {
      WebResourceResponse("text/plain", "utf-8", 500, "Unreadable", emptyMap(), e.toString().byteInputStream())
    }
  }

  private fun handle(message: WebMessageCompat): String {
    if (message.type == WebMessageCompat.TYPE_ARRAY_BUFFER) {
      val o = out ?: return "error: no save open"
      return try {
        o.write(message.arrayBuffer)
        peakPss = maxOf(peakPss, Debug.getPss())
        "ack"
      } catch (e: Exception) {
        out = null
        "error: $e"
      }
    }
    val text = message.data ?: return "error: empty message"
    return try {
      when {
        text == "report" -> report.toString()
        text == "pss" -> "${Debug.getPss() / 1024}"
        text == "native-read" -> nativeRead()
        text == "save-begin" -> {
          out = contentResolver.openOutputStream(uri ?: return "error: no file", "wt")
            ?: return "error: no stream"
          started = SystemClock.elapsedRealtime()
          peakPss = 0
          "ok"
        }
        text == "save-end" -> {
          val o = out ?: return "error: no save open"
          out = null
          o.close()
          "saved in ${SystemClock.elapsedRealtime() - started} ms natively, app PSS peak ${peakPss / 1024} MB"
        }
        text.startsWith("result ") -> {
          Log.i("webwrap-probe", text)
          "ok"
        }
        else -> "error: unknown message"
      }
    } catch (e: Exception) {
      "error: $e"
    }
  }

  private fun nativeRead(): String {
    val u = uri ?: return "error: no file"
    val t = SystemClock.elapsedRealtime()
    var n = 0L
    val buffer = ByteArray(1 shl 20)
    contentResolver.openInputStream(u)?.use { s ->
      while (true) {
        val r = s.read(buffer)
        if (r < 0) break
        n += r
      }
    }
    return "native read: $n bytes in ${SystemClock.elapsedRealtime() - t} ms"
  }
}
