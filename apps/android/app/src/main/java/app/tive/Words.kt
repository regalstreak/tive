package app.tive

import java.net.IDN

/** An address of the web, and whose it is. */
class WebLink(val address: String, val host: String, val isPlain: Boolean)

private val WEB = Regex("""(https?)://([^/?#\\]+)([/?#].*)?""", RegexOption.IGNORE_CASE)

/** None for whatever a browser would not open, or could read differently. */
fun webLink(link: String): WebLink? {
    if (link.any { it.isWhitespace() || it.isISOControl() }) return null
    val authority = WEB.matchEntire(link)?.groupValues?.get(2) ?: return null
    val typed = authority.substringAfterLast('@').replace(Regex(""":\d*$"""), "")
    val host = if (typed.startsWith('[')) typed else runCatching { IDN.toASCII(typed) }.getOrNull()
    if (host.isNullOrEmpty()) return null
    // Letters of other alphabets can look like ours.
    return WebLink(link, host.lowercase(), '@' !in authority && host.equals(typed, ignoreCase = true))
}

private val ADDRESS = Regex("""://|^www\.|[^\s.]\.\p{L}{2,}|@""", RegexOption.IGNORE_CASE)

/** Nobody reading the text of a link would expect it to lead elsewhere: it is that address, or none at all. */
fun saysWhere(text: String, link: WebLink): Boolean {
    if (link.isPlain && !ADDRESS.containsMatchIn(text)) return true
    fun bare(address: String): String {
        val rest = address.substringAfter("://").removePrefix("www.").removeSuffix("/")
        val end = rest.indexOfAny(charArrayOf('/', '?', '#')).takeIf { it >= 0 } ?: rest.length
        return rest.take(end).lowercase() + rest.drop(end)
    }
    val scheme = text.substringBefore("://", "").lowercase()
    val same = scheme.isEmpty() || scheme == link.address.substringBefore("://").lowercase()
    return link.isPlain && same && bare(text) == bare(link.address)
}

/** Only what can be seen, in the order it is in. For names that others chose. */
fun plain(text: String, most: Int = 80): String {
    val hidden = setOf(Character.CONTROL, Character.FORMAT, Character.LINE_SEPARATOR, Character.PARAGRAPH_SEPARATOR, Character.PRIVATE_USE)
    val seen = StringBuilder()
    text.replace(Regex("[\r\n\t]+"), " ").codePoints().filter { Character.getType(it).toByte() !in hidden }
        .forEach { seen.appendCodePoint(it) }
    val clean = seen.trim().toString()
    if (clean.length <= most) return clean
    return clean.take(most).let { if (it.last().isHighSurrogate()) it.dropLast(1) else it } + "…"
}

/** `https://a.example` is `a.example`, but what is not encrypted says so. */
fun siteName(origin: String) = plain(origin.removePrefix("https://"), 300).ifEmpty { "A website" }

/** A tap allows one download, for a moment. */
class Taps {
    private var last: Long? = null

    fun tapped(now: Long) {
        last = now
    }

    fun use(now: Long) = last?.let { now - it in 0..LASTS }.also { last = null } == true

    /** For a tab that the tap opened. */
    fun moveTo(other: Taps) {
        other.last = last
        last = null
    }

    private companion object {
        const val LASTS = 10_000L
    }
}
