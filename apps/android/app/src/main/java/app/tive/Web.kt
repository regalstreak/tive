package app.tive

import android.annotation.SuppressLint
import android.app.Activity
import android.app.DownloadManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Rect
import android.net.Uri
import android.net.http.SslError
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.Message
import android.os.SystemClock
import android.provider.MediaStore
import android.view.MotionEvent
import android.view.PixelCopy
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import kotlin.math.abs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** As in the Mac app: a port, an address, or else something to search for. */
fun address(typed: String): String? {
    val text = typed.trim()
    if (text.isEmpty()) return null
    text.toIntOrNull()?.takeIf { it in 1..65535 }?.let { return "http://localhost:$it" }
    // By way of its redirect, Google answers with a page for old browsers.
    val bare = text.removePrefix("https://").removePrefix("http://").removeSuffix("/")
    if (bare.equals("google.com", ignoreCase = true)) return "https://www.google.com"
    if ("://" in text) return text.takeIf { it.startsWith("http://") || it.startsWith("https://") }
    val host = text.takeWhile { it !in "/:?" }
    if (host == "localhost" || host.endsWith(".local") || host.matches(Regex("""\d+(\.\d+){3}"""))) return "http://$text"
    if ('.' in host && text.none { it.isWhitespace() } && !host.endsWith('.')) return "https://$text"
    return "https://duckduckgo.com/?q=${Uri.encode(text)}"
}

private fun Uri.isOfComputer() = scheme == "http" && (host == "localhost" || host == "127.0.0.1")

/** A page of the browser. Its view is there while the browser is, once it was looked at. */
private class Tab(val opener: Tab? = null) {
    val id = ++made
    var web by mutableStateOf<WebView?>(null)
    /** As on the computer. */
    var address by mutableStateOf("")
    var title by mutableStateOf("")
    var back by mutableStateOf(false)
    var progress by mutableIntStateOf(100)

    /** Why the page is not there, in words. */
    var problem by mutableStateOf<String?>(null)

    /** Its first page can be seen. Until then the view is white, whatever the theme. */
    var painted by mutableStateOf(false)

    /** What the view shows is Chromium's page for an error, which stays until there is another. */
    var broken = false

    /** What it is on its way to, as it is loaded here. */
    var loading = ""

    /** The last that was there, as it is loaded here. */
    var arrived = ""

    /** A page of the computer, or opened by one. */
    val isOfComputer get() = Uri.parse(address.ifEmpty { opener?.address.orEmpty() }).isOfComputer()
    var crashed = 0L
    val taps = Taps()

    fun fail(why: String) {
        problem = why
        broken = true
        title = ""
        progress = 100
    }

    /** Leaves the problem behind, and what the view shows for it. */
    fun retry() {
        problem = null
        if (broken) painted = false
    }

    val name
        get() = title.ifBlank { address.substringAfter("://").substringBefore('/') }.ifBlank { "New tab" }

    companion object {
        private var made = 0
    }
}

/** The tabs of a project. There is always one. */
private class Tabs {
    val all = mutableStateListOf(Tab())
    var chosen by mutableStateOf(all[0])

    /** A new one, after the chosen. */
    fun add(opener: Tab? = null): Tab {
        val tab = Tab(opener)
        all.add(all.indexOf(chosen) + 1, tab)
        chosen = tab
        return tab
    }

    fun close(tab: Tab) {
        val at = all.indexOf(tab)
        if (at < 0) return
        all.removeAt(at)
        if (all.isEmpty()) all.add(Tab())
        if (chosen === tab) chosen = tab.opener?.takeIf { it in all } ?: all[at.coerceAtMost(all.size - 1)]
        tab.web?.destroy()
        tab.web = null
    }
}

/** By folder, so that coming back is no start over. */
private val projects = HashMap<String, Tabs>()

/** Shows pages, and those of the computer as if they were here. */
private class Client(val store: Store) : WebViewClient() {
    /** Whose page it is. */
    lateinit var tab: Tab

    /** Ports that could not be the same here as there. */
    val moved = ConcurrentHashMap<Int, Int>()

    /** The address to load here for one of the computer. */
    fun here(uri: Uri): Uri {
        if (!uri.isOfComputer()) return uri
        val port = if (uri.port > 0) uri.port else 80
        val here = store.forward(port) ?: return uri
        if (here != port) moved[here] = port
        return uri.buildUpon().encodedAuthority("localhost:$here").build()
    }

    /** And back, for showing it. */
    fun there(address: String): String {
        val uri = Uri.parse(address)
        val port = moved[uri.port] ?: return address
        return if (uri.isOfComputer()) uri.buildUpon().encodedAuthority("localhost:$port").build().toString() else address
    }

    /** On a thread of its own, so it can wait: every port a page asks for leads to the computer. */
    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        val port = if (request.url.port > 0) request.url.port else 80
        if (!request.url.isOfComputer() || moved.containsKey(port)) return null
        // Who may use it is decided where it arrives, by `guard.rs`: not all that asks is seen here.
        val here = store.forward(port, foreign = !request.isForMainFrame && !tab.isOfComputer)
        if (here == null || here == port) return null
        // Another app on this phone has that port, and is not what the page means.
        val why = "Another app on this phone uses port $port".byteInputStream()
        return WebResourceResponse("text/plain", "utf-8", 502, "Bad Gateway", emptyMap(), why)
    }

    /** Mail addresses and the like open where they belong, when tapped. */
    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
        if (request.url.scheme == "http" || request.url.scheme == "https") return false
        if (request.hasGesture() && request.url.scheme in listOf("mailto", "tel", "sms", "geo", "market")) {
            runCatching { view.context.startActivity(Intent(Intent.ACTION_VIEW, request.url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        }
        return true
    }

    private fun look(view: WebView) {
        // It would be about the page that did not load.
        if (tab.broken) return
        val address = view.url.orEmpty().takeIf { it.startsWith("http") } ?: return
        // A website may only want it. As the tab's address, it would load later as if it was typed.
        if (Uri.parse(address).isOfComputer() && address != tab.arrived) return
        tab.address = there(address)
        tab.title = view.title.orEmpty().takeIf { it != address && "://$it" !in address }.orEmpty()
        tab.back = view.canGoBack()
    }

    override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) {
        tab.arrived = url
        look(view)
    }

    override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
        if (url != tab.loading) tab.retry()
        tab.loading = url
        look(view)
    }

    override fun onPageCommitVisible(view: WebView, url: String) {
        if (tab.problem != null) return
        tab.broken = false
        tab.painted = true
        look(view)
    }

    override fun onPageFinished(view: WebView, url: String) {
        look(view)
        // Not every page is said to be visible.
        view.postVisualStateCallback(0, object : WebView.VisualStateCallback() {
            override fun onComplete(request: Long) {
                if (!tab.broken) tab.painted = true
            }
        })
    }

    override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
        if (!request.isForMainFrame) return
        tab.loading = request.url.toString()
        val address = there(tab.loading)
        if (tab.isOfComputer || !request.url.isOfComputer()) tab.address = address
        tab.fail(reason(error.errorCode, error.description.toString(), Uri.parse(address)))
    }

    private fun reason(code: Int, text: String, uri: Uri): String {
        val host = uri.host.orEmpty()
        return when {
            uri.isOfComputer() && !store.connected -> "Your computer cannot be reached right now"
            uri.isOfComputer() && code != ERROR_TIMEOUT && code != ERROR_REDIRECT_LOOP ->
                "Nothing answers at port ${if (uri.port > 0) uri.port else 80} of your computer. Is the server running?"
            "INTERNET_DISCONNECTED" in text -> "This phone is offline"
            code == ERROR_HOST_LOOKUP -> "There is no website called $host, or this phone is offline"
            code == ERROR_CONNECT -> "$host does not take the connection"
            code == ERROR_TIMEOUT -> "$host took too long to answer"
            code == ERROR_REDIRECT_LOOP -> "$host keeps sending the browser in circles"
            code == ERROR_FAILED_SSL_HANDSHAKE -> "No safe connection to $host could be made"
            code == ERROR_UNSUPPORTED_SCHEME || code == ERROR_BAD_URL -> "This address is not one the browser can open"
            "EMPTY_RESPONSE" in text -> "$host ended the connection without an answer"
            else -> "The connection to $host was lost"
        }
    }

    /** Refused, as it would be by any browser that is not told otherwise. */
    @SuppressLint("WebViewClientOnReceivedSslError")
    override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
        handler.cancel()
        if (error.url != tab.loading) return
        val why = when (error.primaryError) {
            SslError.SSL_EXPIRED, SslError.SSL_DATE_INVALID, SslError.SSL_NOTYETVALID -> "has run out"
            SslError.SSL_IDMISMATCH -> "is for another website"
            else -> "is from nobody this phone trusts"
        }
        tab.fail("Not safe: the certificate of ${Uri.parse(error.url).host} $why")
    }

    /** What draws the pages ended, by itself or as memory was short. The view is of no more use. */
    override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
        val now = SystemClock.elapsedRealtime()
        // The page itself may be the reason, and would be again.
        if (now - tab.crashed < 30_000) tab.fail("It stopped working")
        tab.crashed = now
        if (tab.web === view) tab.web = null
        tab.back = false
        (view.parent as? ViewGroup)?.removeView(view)
        view.destroy()
        return true
    }
}

/** A page waits for files, and what asks for them while the browser is open. */
private var choosing: ValueCallback<Array<Uri>>? = null
private var chooser: ActivityResultLauncher<Intent>? = null

/** Sites that were told not to save anything by themselves, until the browser is left. */
private val refused = HashSet<String>()

/** Without a tap, a page has to ask, and does so once. */
private fun mayDownload(store: Store, tab: Tab, address: String, name: String, onYes: () -> Unit) {
    if (tab.taps.use(SystemClock.uptimeMillis())) return onYes()
    val site = Uri.parse(tab.address.ifEmpty { address }).let { "${it.scheme}://${it.authority}" }
    if (site in refused || store.questions.any { it.kind == Question.Kind.Save }) return
    val facts = listOf(Triple("File", name, false), Triple("From", plain(Uri.parse(address).authority.orEmpty(), 300), true))
    val detail = "You did not tap anything for this. If you say no, this website cannot ask again until you leave the browser."
    store.questions += Question(
        "${siteName(site)} wants to save a file", detail, "Save", "Don’t save", facts, Question.Kind.Save, { refused += site }, onYes,
    )
}

private const val MOST_DOWNLOADS = 3

/** Those of pages of the computer, which are ours to load. */
private val ownDownloads = AtomicInteger()
private val otherDownloads = HashSet<Long>()

private fun running(manager: DownloadManager): Int {
    if (otherDownloads.isEmpty()) return ownDownloads.get()
    val open = DownloadManager.STATUS_PENDING or DownloadManager.STATUS_RUNNING or DownloadManager.STATUS_PAUSED
    val asked = DownloadManager.Query().setFilterById(*otherDownloads.toLongArray()).setFilterByStatus(open)
    return ownDownloads.get() + (runCatching { manager.query(asked)?.use { it.count } }.getOrNull() ?: 0)
}

/**
 * From the computer itself. The system's own way is another app, and those are not let in.
 * Goes on only as long as the browser is open.
 */
private fun downloadHere(context: Context, store: Store, address: String, agent: String, name: String, mime: String?) {
    if (Build.VERSION.SDK_INT < 29) {
        store.toast = "Saving files of your computer needs Android 10"
        return
    }
    val cookies = CookieManager.getInstance().getCookie(address)
    ownDownloads.incrementAndGet()
    store.toast = "Saving $name to Downloads"
    thread(name = "download") {
        val resolver = context.applicationContext.contentResolver
        var file: Uri? = null
        val saved = runCatching {
            val connection = URL(address).openConnection() as HttpURLConnection
            // It would take the cookies along.
            connection.instanceFollowRedirects = false
            connection.setRequestProperty("User-Agent", agent)
            // As for what a user opens: whoever wanted this file was asked about already.
            connection.setRequestProperty("Sec-Fetch-Site", "none")
            cookies?.let { connection.setRequestProperty("Cookie", it) }
            check(connection.responseCode == 200)
            val about = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, name)
                put(MediaStore.Downloads.MIME_TYPE, mime?.ifEmpty { null } ?: "application/octet-stream")
                put(MediaStore.Downloads.IS_PENDING, 1)
            }
            val made = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, about)!!
            file = made
            connection.inputStream.use { from -> resolver.openOutputStream(made)!!.use { from.copyTo(it) } }
            resolver.update(made, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        }.isSuccess
        if (!saved) file?.let { runCatching { resolver.delete(it, null, null) } }
        ownDownloads.decrementAndGet()
        store.onMain { store.toast = if (saved) "Saved $name to Downloads" else "Could not save $name" }
    }
}

private fun download(context: Context, store: Store, tab: Tab, address: String, agent: String, disposition: String?, mime: String?) {
    if (!URLUtil.isHttpUrl(address) && !URLUtil.isHttpsUrl(address)) {
        store.toast = "This kind of download does not work here yet"
        return
    }
    val name = plain(URLUtil.guessFileName(address, disposition, mime), 120)
    mayDownload(store, tab, address, name) { save(context, store, address, agent, name, mime) }
}

private fun save(context: Context, store: Store, address: String, agent: String, name: String, mime: String?) {
    val manager = context.getSystemService(DownloadManager::class.java)
    if (running(manager) >= MOST_DOWNLOADS) {
        store.toast = "$name was not saved: $MOST_DOWNLOADS downloads are still running"
        return
    }
    if (Uri.parse(address).isOfComputer()) return downloadHere(context, store, address, agent, name, mime)
    val request = DownloadManager.Request(Uri.parse(address)).setMimeType(mime).addRequestHeader("User-Agent", agent)
        .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
    CookieManager.getInstance().getCookie(address)?.let { request.addRequestHeader("Cookie", it) }
    val started = runCatching {
        request.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
        otherDownloads += manager.enqueue(request)
    }
    store.toast = if (started.isSuccess) "Saving $name to Downloads" else "Could not save $name"
}

@SuppressLint("SetJavaScriptEnabled", "ClickableViewAccessibility")
private fun view(context: Context, client: Client, tabs: Tabs, tab: Tab): WebView {
    val view = WebView(context)
    // Or it is as high as its page, and a page as high as its view, which can come to nothing.
    view.layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    view.settings.apply {
        javaScriptEnabled = true
        domStorageEnabled = true
        useWideViewPort = true
        loadWithOverviewMode = true
        builtInZoomControls = true
        displayZoomControls = false
        // Many sites send whoever says to be part of an app a page for phones of
        // long ago, or do not let them log in.
        userAgentString = userAgentString.replace("; wv", "").replace(Regex("Version/[0-9.]+ "), "")
        mediaPlaybackRequiresUserGesture = true
        // A link may open another tab, but only when tapped.
        setSupportMultipleWindows(true)
        javaScriptCanOpenWindowsAutomatically = false
    }
    client.tab = tab
    view.webViewClient = client
    CookieManager.getInstance().setAcceptThirdPartyCookies(view, true)
    view.setDownloadListener { address, agent, disposition, mime, _ -> download(context, client.store, tab, address, agent, disposition, mime) }
    val slop = ViewConfiguration.get(context).scaledTouchSlop
    var from = 0f to 0f
    view.setOnTouchListener { _, event ->
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            from = event.x to event.y
            // What a finger does on a page is for the page. Scrolling is never quite straight, and
            // would drag the tools away; the line above it and going back still do.
            view.parent?.requestDisallowInterceptTouchEvent(true)
        }
        val still = abs(event.x - from.first) < slop && abs(event.y - from.second) < slop
        if (event.actionMasked == MotionEvent.ACTION_UP && still) tab.taps.tapped(event.eventTime)
        false
    }
    view.webChromeClient = object : WebChromeClient() {
        override fun onProgressChanged(view: WebView, percent: Int) {
            tab.progress = percent
        }

        override fun onReceivedTitle(view: WebView, title: String) {
            if (!tab.broken) tab.title = title
        }

        override fun onCreateWindow(view: WebView, isDialog: Boolean, isTapped: Boolean, answer: Message): Boolean {
            if (!isTapped) return false
            val opened = tabs.add(tab)
            tab.taps.moveTo(opened.taps)
            val made = view(context, Client(client.store).also { it.moved.putAll(client.moved) }, tabs, opened)
            opened.web = made
            (answer.obj as WebView.WebViewTransport).webView = made
            answer.sendToTarget()
            return true
        }

        override fun onShowFileChooser(
            view: WebView, done: ValueCallback<Array<Uri>>, wanted: FileChooserParams,
        ): Boolean {
            // The one before was left without an answer.
            choosing?.onReceiveValue(null)
            choosing = done
            return runCatching { chooser?.launch(wanted.createIntent()) != null }.getOrDefault(false).also { if (!it) choosing = null }
        }

        override fun onCloseWindow(window: WebView) = tabs.close(tab)
    }
    tab.painted = false
    tab.broken = false
    tab.web = view
    return view
}

@Composable
fun WebPage(store: Store, nav: Navigator) {
    val context = LocalContext.current
    val focus = LocalFocusManager.current
    val scope = rememberCoroutineScope()
    val files = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val several = result.data?.clipData?.let { data -> Array(data.itemCount) { data.getItemAt(it).uri } }
        choosing?.onReceiveValue(several ?: WebChromeClient.FileChooserParams.parseResult(result.resultCode, result.data))
        choosing = null
    }
    DisposableEffect(files) {
        chooser = files
        onDispose { chooser = null }
    }
    val folder = store.meta.cwd.orEmpty()
    val tabs = remember(folder) { projects.getOrPut(folder) { Tabs() } }
    val tab = tabs.chosen
    val web = tab.web
    var typed by remember(tab) { mutableStateOf(TextFieldValue(tab.address)) }
    var writing by remember(tab) { mutableStateOf(false) }
    // A page that loads, redirects or commits must not rewrite an address being typed.
    LaunchedEffect(tab.address, writing) {
        if (!writing && typed.text != tab.address) typed = TextFieldValue(tab.address)
    }
    fun visit(tab: Tab, to: String) {
        focus.clearFocus()
        val view = tab.web ?: view(context, Client(store), tabs, tab)
        tab.address = to
        tab.retry()
        scope.launch {
            val client = view.webViewClient as Client
            val uri = withContext(Dispatchers.IO) { client.here(Uri.parse(to)) }
            // It may have been closed meanwhile.
            if (tab.web === view) {
                tab.loading = uri.toString()
                view.loadUrl(tab.loading)
            }
        }
    }
    LaunchedEffect(folder, store.connected) { store.command("servers") }
    LaunchedEffect(store.wantsPage) {
        val page = store.wantsPage ?: return@LaunchedEffect
        store.wantsPage = null
        // One that is open already is not opened again.
        tabs.all.firstOrNull { it.address.trimEnd('/') == page.trimEnd('/') }?.let { tabs.chosen = it; return@LaunchedEffect }
        if (tab.address.isNotEmpty()) tabs.add()
        visit(tabs.chosen, page)
    }
    // A tab from before loads again once it is looked at, and one whose view was lost.
    LaunchedEffect(tab, store.connected, web == null) {
        if (store.connected && tab.web == null && tab.address.isNotEmpty() && tab.problem == null) visit(tab, tab.address)
    }
    DisposableEffect(tabs) {
        onDispose {
            tabs.all.forEach { one ->
                one.web?.destroy()
                one.web = null
                one.back = false
            }
            // Other apps on the phone could use the ports as well.
            store.stopForwarding()
            refused.clear()
            store.questions.removeAll { it.kind == Question.Kind.Save }
        }
    }
    fun back() {
        tab.retry()
        web?.goBack()
    }
    BackHandler(tab.back) { back() }

    Column(Modifier.fillMaxSize()) {
        // One page needs no tab, and the tools above already have theirs.
        if (tabs.all.size > 1) TabStrip(
            tabs.all, tab, { it.id }, { it.name }, "Close this tab", { tabs.chosen = it }, { tabs.close(it) },
            { if (tab.address.isNotEmpty()) tabs.add() }, Modifier.fillMaxWidth(),
        )
        Column(Modifier.weight(1f).background(colors.canvas).imePadding()) {
        Row(Modifier.padding(start = 2.dp, end = 10.dp), Arrangement.spacedBy(0.dp), Alignment.CenterVertically) {
            if (tab.back) RoundButton("back", "Back") { back() } else Spacer(Modifier.width(8.dp))
            Box(
                Modifier.weight(1f).height(38.dp).lit(if (writing) Lit.Typing else Lit.Well, CircleShape)
                    .padding(start = 15.dp, end = if (web != null) 0.dp else 15.dp),
                Alignment.CenterStart,
            ) {
                val hint = "Port, address or search"
                if (typed.text.isEmpty()) Txt(hint, color = colors.faint, lines = 1)
                BasicTextField(
                    typed, { typed = it },
                    Modifier.fillMaxWidth().padding(end = if (web != null) 40.dp else 0.dp).onFocusChanged {
                        writing = it.isFocused
                        // After the tap has put the cursor somewhere.
                        if (it.isFocused) scope.launch { delay(80); typed = typed.copy(selection = TextRange(0, typed.text.length)) }
                    }.semantics { contentDescription = hint }, singleLine = true, cursorBrush = SolidColor(colors.accent),
                    textStyle = TextStyle(color = colors.text, fontSize = 15.sp),
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                    keyboardActions = KeyboardActions { address(typed.text)?.let { visit(tab, it) } },
                )
                if (web != null) {
                    val loads = tab.progress < 100 && tab.problem == null
                    val end = Modifier.align(Alignment.CenterEnd)
                    if (loads) RoundButton("close", "Stop", end, glyph = 15.dp, color = colors.muted) { web.stopLoading() }
                    else RoundButton("reload", "Reload", end, glyph = 17.dp, color = colors.muted) {
                        if (tab.problem != null) visit(tab, tab.address) else web.reload()
                    }
                }
            }
            if (web != null) {
                RoundButton("camera", "Add a picture of it to the message") {
                    // Chromium draws the page on the GPU, so it is copied from the window rather than drawn.
                    val window = (context as? Activity)?.window
                    val picture = Bitmap.createBitmap(web.width.coerceAtLeast(1), web.height.coerceAtLeast(1), Bitmap.Config.ARGB_8888)
                    val at = IntArray(2).also { web.getLocationInWindow(it) }
                    val spot = Rect(at[0], at[1], at[0] + web.width, at[1] + web.height)
                    if (window == null) store.toast = "Could not take a picture of the page"
                    else PixelCopy.request(
                        window, spot, picture, { result ->
                            if (result != PixelCopy.SUCCESS) {
                                store.toast = "Could not take a picture of the page"
                            } else {
                                draft.files += outgoing("page.jpg", picture)
                                draft.put("${draft.text.trimEnd()} ${tab.address} ".trimStart())
                                nav.place = null
                            }
                        }, Handler(Looper.getMainLooper()),
                    )
                }
                if (tabs.all.size == 1) RoundButton("plus", "New tab") { tabs.add() }
            }
        }
        Box(Modifier.fillMaxWidth().padding(top = 6.dp).height(2.dp)) {
            if (tab.progress < 100 && web != null && tab.problem == null) {
                Box(Modifier.fillMaxWidth(tab.progress / 100f).fillMaxHeight().background(colors.accent))
            }
        }
        Swap(tab, Modifier.weight(1f), { it.id }, { tabs.all.indexOf(it) }) { shown ->
            Box(Modifier.fillMaxSize()) {
                shown.web?.let { view ->
                    // Without a first page it paints all it is let, which would be the whole screen.
                    key(view) { AndroidView({ view }, Modifier.fillMaxSize().navigationBarsPadding().clipToBounds()) }
                }
                val problem = shown.problem
                when {
                    problem != null -> Failed(problem) { visit(shown, shown.address) }
                    shown.address.isEmpty() -> Servers(store) { visit(shown, it) }
                    !shown.painted -> Box(Modifier.fillMaxSize().background(colors.canvas))
                }
            }
        }
    }
}
}

/** Instead of the page for errors that Chromium has. */
@Composable
private fun Failed(why: String, onAgain: () -> Unit) = Column(
    Modifier.fillMaxSize().background(colors.canvas).solid().padding(32.dp), Arrangement.Center, Alignment.CenterHorizontally,
) {
    Txt("This page did not load", size = 17.sp, weight = FontWeight.Medium)
    Txt(why, Modifier.padding(top = 5.dp, bottom = 20.dp), color = colors.muted, align = TextAlign.Center)
    Pill("Try again", onTap = onAgain)
}

/** Instead of an empty page: what runs on the computer. */
@Composable
private fun Servers(store: Store, onVisit: (String) -> Unit) {
    val servers = store.servers
    if (servers.isNullOrEmpty()) {
        Column(Modifier.fillMaxSize().padding(24.dp), Arrangement.Center, Alignment.CenterHorizontally) {
            if (servers == null) {
                Working()
                return@Column
            }
            Txt("Nothing is running yet", size = 17.sp, weight = FontWeight.Medium)
            val how = "Start your app, in the terminal or by asking the agent, and it shows up here"
            Txt(how, Modifier.padding(top = 5.dp, bottom = 20.dp), color = colors.muted, align = TextAlign.Center)
            Pill("Look again") { store.command("servers") }
        }
        return
    }
    // Those of this project first, as one of them is what was meant.
    val (ours, others) = servers.partition { it.ours }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(horizontal = 8.dp, vertical = 6.dp)) {
        for ((title, some) in listOf((if (ours.isEmpty()) "" else "This project") to ours, (if (ours.isEmpty()) "Running on your computer" else "Also running") to others)) {
            if (some.isEmpty()) continue
            Txt(title, Modifier.padding(start = 12.dp, top = 14.dp, bottom = 4.dp), size = 13.sp, color = colors.muted, weight = FontWeight.Medium)
            some.forEach { server ->
                Row(
                    Modifier.fillMaxWidth().press { onVisit("http://localhost:${server.port}") }.heightIn(min = 48.dp).padding(horizontal = 12.dp),
                    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                ) {
                    Icon("globe", size = 18.dp, color = if (server.ours) colors.added else colors.faint)
                    Txt("localhost:${server.port}", size = 16.sp)
                    Gap()
                    Txt(server.name, size = 13.5.sp, color = colors.faint, lines = 1)
                }
            }
        }
    }
}
