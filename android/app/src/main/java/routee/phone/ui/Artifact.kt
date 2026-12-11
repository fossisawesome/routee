// A chat's pages and documents: the list, and one opened with its page running in a walled WebView.
package routee.phone.ui

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import routee.phone.ArtifactsView
import routee.phone.OpenArtifact
import routee.phone.Phone
import routee.phone.logic.artifactFileName
import routee.phone.logic.artifactMime
import routee.phone.logic.showsAsPage
import routee.phone.logic.walledPage

/** Characters of code drawn as text; copying and saving take the whole of it. */
private const val CODE_SHOWN = 20_000

/** The chat's pages and documents, newest first; one opens in its own sheet on top. */
@Composable
internal fun ArtifactsSheet(view: ArtifactsView?) {
    var last by remember { mutableStateOf(view) }
    if (view != null) last = view
    val shown = last
    Sheet(view != null && view.open == null, { Phone.closeArtifacts() }, "Pages and documents") {
        val c = LocalColors.current
        val list = shown?.list
        when {
            list == null -> Box(Modifier.padding(22.dp)) { Working("Loading") }
            list.state != "ok" -> Text("That chat is gone.", Modifier.padding(22.dp), color = c.dim, fontSize = 14.sp)
            list.items.isEmpty() -> Text("Nothing here yet. Long HTML or SVG in a reply, and .html, .svg or .md files the agent writes, show up here.", Modifier.padding(22.dp), color = c.dim, fontSize = 14.sp)
            else -> list.items.forEachIndexed { i, item ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .riseIn(wait = minOf(i, 8) * 25L)
                        .clickable(role = Role.Button) { Phone.openArtifact(item.id, item.name, item.kind) }
                        .heightIn(min = 56.dp)
                        .padding(horizontal = 22.dp, vertical = Space.s2),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    Icon(Icons.file, null, Modifier.size(20.dp), tint = c.dim)
                    Text(item.name, Modifier.weight(1f), fontSize = 16.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(item.kind, color = c.dim, fontSize = TypeScale.fsSm)
                }
            }
        }
        Spacer(Modifier.size(4.dp))
    }
    ArtifactSheet(shown?.open, view?.open != null)
}

@Composable
private fun ArtifactSheet(open: OpenArtifact?, visible: Boolean) {
    val context = LocalContext.current
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(artifactMime(open?.kind ?: "md"))) { uri ->
        val text = open?.text
        if (uri != null && text != null) {
            runCatching { context.contentResolver.openOutputStream(uri, "wt")?.use { it.write(text.toByteArray(Charsets.UTF_8)) } }
        }
    }
    Sheet(visible, { Phone.closeArtifact() }, open?.name ?: "") {
        val c = LocalColors.current
        val text = open?.text
        Row(Modifier.padding(horizontal = 18.dp, vertical = Space.s1), horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
            Pill("Back", Modifier.weight(1f)) { Phone.closeArtifact() }
            Pill("Copy", Modifier.weight(1f), enabled = text != null) {
                context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(open?.name ?: "artifact", text ?: ""))
            }
            Pill("Save", Modifier.weight(1f), enabled = text != null) { save.launch(artifactFileName(open?.kind ?: "md", open?.name ?: "")) }
        }
        when {
            open == null -> {}
            open.trouble != null -> Text(open.trouble, Modifier.padding(22.dp), color = c.warn, fontSize = 14.sp)
            text == null -> Box(Modifier.padding(22.dp)) { Working("Loading") }
            showsAsPage(open.kind, open.trusted) -> WalledPage(open.kind, text)
            open.kind == "md" -> Box(Modifier.padding(horizontal = 22.dp, vertical = Space.s2)) { Reply(text) }
            else -> {
                if (open.kind != "md") {
                    Text(
                        "This folder isn't trusted, so the page isn't run. Its code:",
                        Modifier.padding(horizontal = 22.dp, vertical = Space.s2), color = c.dim, fontSize = TypeScale.fsMd,
                    )
                }
                Box(Modifier.padding(horizontal = 18.dp, vertical = Space.s1)) {
                    Code(if (text.length > CODE_SHOWN) text.take(CODE_SHOWN) + "\n…" else text, c.fg)
                }
            }
        }
        Spacer(Modifier.size(8.dp))
    }
}

/** The page, run in a WebView with no network, no storage, no files and no way into the app. */
@Composable
private fun WalledPage(kind: String, body: String) {
    val page = remember(kind, body) { walledPage(kind, body) }
    var shown by remember { mutableStateOf<WebView?>(null) }
    DisposableEffect(Unit) { onDispose { shown?.destroy() } }
    AndroidView(
        modifier = Modifier.fillMaxWidth().height(520.dp).padding(horizontal = 10.dp),
        factory = { context -> walledWebView(context).also { shown = it } },
        update = { web ->
            if (web.tag != page) {
                web.tag = page
                // No base address: the page has an origin of its own and nothing to reach.
                web.loadDataWithBaseURL(null, page, "text/html", "utf-8", null)
            }
        },
    )
}

private val ALLOWED_SCHEMES = setOf("data", "blob", "about")

@SuppressLint("SetJavaScriptEnabled")
private fun walledWebView(context: Context): WebView = WebView(context).apply {
    settings.apply {
        javaScriptEnabled = true
        allowFileAccess = false
        allowContentAccess = false
        domStorageEnabled = false
        blockNetworkLoads = true
        blockNetworkImage = true
        setGeolocationEnabled(false)
        javaScriptCanOpenWindowsAutomatically = false
        setSupportMultipleWindows(false)
        cacheMode = WebSettings.LOAD_NO_CACHE
        mediaPlaybackRequiresUserGesture = true
    }
    // The page asks for nothing and is told nothing: no bridge object is ever added.
    webViewClient = object : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
            if (request.url.scheme in ALLOWED_SCHEMES) null else WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), "".byteInputStream())
    }
    webChromeClient = object : WebChromeClient() {
        override fun onPermissionRequest(request: PermissionRequest) = request.deny()
        override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: android.os.Message?) = false
        override fun onJsAlert(view: WebView, url: String?, message: String?, result: JsResult): Boolean = result.cancel().let { true }
        override fun onJsConfirm(view: WebView, url: String?, message: String?, result: JsResult): Boolean = result.cancel().let { true }
        override fun onJsPrompt(view: WebView, url: String?, message: String?, defaultValue: String?, result: android.webkit.JsPromptResult): Boolean = result.cancel().let { true }
    }
}
