package de.gitoodo.app.mobile

import android.content.res.Configuration
import android.os.Bundle
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  // The system bars' heights in CSS pixels: the app draws edge to edge, but WebView reports no
  // safe-area inset, so the page takes them from here (--m-system-top/-bottom in mobile.css).
  @Volatile private var top = 0f
  @Volatile private var bottom = 0f

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  // The manifest keeps the activity across uiMode changes, so the bars keep the icon colour
  // chosen at start; choosing again lets a switch to dark or light while the app runs show
  // light or dark icons over the page.
  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    enableEdgeToEdge()
  }

  override fun onWebViewCreate(webView: WebView) {
    // Read once by the page when it starts, pushed again whenever the bars change.
    webView.addJavascriptInterface(Insets(), "GitoodoInsets")
    ViewCompat.setOnApplyWindowInsetsListener(webView) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
      )
      val density = resources.displayMetrics.density
      top = bars.top / density
      bottom = bars.bottom / density
      webView.evaluateJavascript(
        "(s=>{s.setProperty('--m-system-top','${top}px');" +
          "s.setProperty('--m-system-bottom','${bottom}px')})(document.documentElement.style)",
        null,
      )
      ViewCompat.onApplyWindowInsets(view, insets)
    }
  }

  private inner class Insets {
    @JavascriptInterface fun top(): Float = this@MainActivity.top

    @JavascriptInterface fun bottom(): Float = this@MainActivity.bottom
  }
}
