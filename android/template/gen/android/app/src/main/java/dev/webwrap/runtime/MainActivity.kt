package dev.webwrap.runtime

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
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  // Pop-ups go to the browser (spec G2). wry sets its own chrome client
  // after this hook, so the wrap is posted to run once creation is done.
  // API 24-25 cannot read a WebView's chrome client back, so there pop-ups
  // keep Android's default: they load in place, under the navigation policy.
  override fun onWebViewCreate(webView: WebView) {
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
    // The pop-up's first URL arrives in a throwaway WebView.
    val probe = WebView(view.context)
    probe.webViewClient = object : WebViewClient() {
      override fun shouldOverrideUrlLoading(v: WebView, request: WebResourceRequest): Boolean {
        openInBrowser(activity, request.url)
        v.destroy()
        return true
      }
    }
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
