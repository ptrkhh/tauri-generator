package dev.webwrap.runtime

import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Message
import android.util.Log
import android.view.View
import android.webkit.ConsoleMessage
import android.webkit.GeolocationPermissions
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private val files = Files(this)
  private var webView: WebView? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Edge to edge (forced from Android 15), the site would draw under the
    // status bar, the cutout and the keyboard: its top menu under the clock.
    ViewCompat.setOnApplyWindowInsetsListener(findViewById(android.R.id.content)) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime(),
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
    files.receive(intent)
  }

  // launchMode singleTask: a file opened while the app runs comes here.
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    files.receive(intent)
  }

  @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
  override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
    if (!files.onResult(requestCode, resultCode, data)) super.onActivityResult(requestCode, resultCode, data)
  }

  /** From the runtime (lib.rs), once the spec is checked and before the page opens. */
  fun enableFiles(script: String, origins: String, frames: String, mode: String) {
    val lines = { text: String -> text.split('\n').filter(String::isNotEmpty) }
    webView?.let { files.enable(it, script, lines(origins), lines(frames), mode) }
  }

  /** From the runtime: the top level left the trusted origins. */
  fun revokeFiles() = files.revoke()

  // Pop-ups go to the browser (spec G2). wry sets its own chrome client
  // after this hook, so the wrap is posted to run once creation is done.
  // API 24-25 cannot read a WebView's chrome client back, so there pop-ups
  // keep Android's default: they load in place, under the navigation policy.
  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    // Android's WebView has no downloads. blob: and data: links are caught
    // in the page (android-bridge.js); a download from the web goes to the
    // browser, which has its own downloads. Any frame can start one, an ad's
    // too, with no tap: so the user is asked first.
    webView.setDownloadListener { url, _, disposition, mime, _ ->
      val uri = Uri.parse(url)
      if (uri.scheme != "https" && uri.scheme != "http") {
        Log.i("webwrap", "download-dropped ${uri.scheme}")
      } else if (!isFinishing && !isDestroyed) {
        Log.i("webwrap", "download-ask ${uri.host}")
        AlertDialog.Builder(this)
          .setTitle("Download ${URLUtil.guessFileName(url, disposition, mime)}?")
          .setMessage("It downloads in your browser, from ${uri.host}.")
          .setPositiveButton("Open browser") { _, _ -> openInBrowser(this, uri) }
          .setNegativeButton("Cancel", null)
          .show()
      }
    }
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
    webView.post {
      val wry = webView.webChromeClient ?: return@post
      webView.webChromeClient = PopupsToBrowser(wry, this)
      webView.settings.setSupportMultipleWindows(true)
    }
  }
}

/** Opens an http(s) URL in the browser; anything else is dropped. */
fun openInBrowser(activity: android.app.Activity, url: Uri) {
  if (url.scheme != "https" && url.scheme != "http") {
    Log.i("webwrap", "popup-dropped $url")
    return
  }
  Log.i("webwrap", "popup-browser $url")
  try {
    activity.startActivity(Intent(Intent.ACTION_VIEW, url).addCategory(Intent.CATEGORY_BROWSABLE))
  } catch (e: ActivityNotFoundException) {
    Log.w("webwrap", "popup-no-browser $url")
  }
}

/**
 * wry's chrome client, plus onCreateWindow. RustWebChromeClient is final, so
 * this forwards every method it overrides; CI compares the two lists.
 */
class PopupsToBrowser(private val wry: WebChromeClient, private val activity: android.app.Activity) :
  WebChromeClient() {
  override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean {
    // As on Windows (D1), only a pop-up the user asked for may open anything.
    if (!isUserGesture) {
      Log.i("webwrap", "popup-no-gesture")
      return false
    }
    // The pop-up's first URL arrives in a throwaway WebView, destroyed once
    // that URL is known or after 10 s (window.open() with no URL).
    val probe = WebView(view.context)
    var done = false
    val finish = Runnable {
      if (!done) {
        done = true
        probe.destroy()
      }
    }
    probe.webViewClient = object : WebViewClient() {
      override fun shouldOverrideUrlLoading(v: WebView, request: WebResourceRequest): Boolean {
        if (!done) openInBrowser(activity, request.url)
        v.post(finish)
        return true
      }
    }
    view.postDelayed(finish, 10_000)
    (resultMsg.obj as WebView.WebViewTransport).webView = probe
    resultMsg.sendToTarget()
    return true
  }

  override fun onShowCustomView(view: View, callback: CustomViewCallback) = wry.onShowCustomView(view, callback)
  override fun onHideCustomView() = wry.onHideCustomView()
  override fun onPermissionRequest(request: PermissionRequest) = wry.onPermissionRequest(request)
  override fun onJsAlert(view: WebView, url: String, message: String, result: JsResult) =
    wry.onJsAlert(view, url, message, result)
  override fun onJsConfirm(view: WebView, url: String, message: String, result: JsResult) =
    wry.onJsConfirm(view, url, message, result)
  override fun onJsPrompt(view: WebView, url: String, message: String, defaultValue: String, result: JsPromptResult) =
    wry.onJsPrompt(view, url, message, defaultValue, result)
  override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) =
    wry.onGeolocationPermissionsShowPrompt(origin, callback)
  override fun onShowFileChooser(
    webView: WebView,
    filePathCallback: ValueCallback<Array<Uri>>,
    fileChooserParams: FileChooserParams
  ) = wry.onShowFileChooser(webView, filePathCallback, fileChooserParams)
  override fun onConsoleMessage(consoleMessage: ConsoleMessage) = wry.onConsoleMessage(consoleMessage)
  override fun onReceivedTitle(view: WebView, title: String) = wry.onReceivedTitle(view, title)
}
