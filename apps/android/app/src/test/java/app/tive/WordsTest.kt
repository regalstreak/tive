package app.tive

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WordsTest {
    @Test
    fun onlyTheWebOpens() {
        assertEquals("a.example", webLink("HTTPS://A.example:8443/b?c#d")?.host)
        assertEquals("localhost", webLink("http://localhost:3000")?.host)
        val others = listOf(
            "httpx://a.example", "http:a.example", "https://", "https:///a", "javascript:alert(1)", "intent://a#Intent;end", "file:///etc/hosts",
            "https://a.example\\@evil.example/", "https://a.example/ b", "https://a.example/\u0000", "xhttp://a.example", "a.example",
        )
        others.forEach { assertNull(it, webLink(it)) }
        assertEquals("evil.example", webLink("https://good.example@evil.example/")?.host)
        assertEquals("xn--pple-43d.com", webLink("https://аpple.com")?.host)
    }

    @Test
    fun aLinkThatSaysWhereItLeadsNeedsNoQuestion() {
        fun says(text: String, link: String) = saysWhere(text, webLink(link)!!)
        assertTrue(says("https://a.example/b", "https://a.example/b"))
        assertTrue(says("a.example", "https://www.A.example/"))
        assertTrue(says("the docs", "https://a.example"))
        assertFalse(says("the docs", "https://good.example@evil.example"))
        assertFalse(says("see good.example", "https://evil.example"))
        assertFalse(says("https://good.example", "https://evil.example"))
        assertFalse(says("a.example", "https://a.example/other"))
        assertFalse(says("a.example/B", "https://a.example/b"))
        assertFalse(says("https://a.example", "http://a.example"))
        assertFalse(says("https://good.example@evil.example", "https://good.example@evil.example"))
        assertFalse("looks like another", says("https://аpple.com", "https://аpple.com"))
    }

    @Test
    fun namesCannotHideOrTurnAnything() {
        assertEquals("reportfdp.exe", plain("report\u202Efdp.exe"))
        assertEquals("a b", plain("a\u200B\n\tb\u0007"))
        assertEquals("aaaa…", plain("a".repeat(9), 4))
        assertEquals("a.example", siteName("https://a.example"))
        assertEquals("http://a.example", siteName("http://a.example"))
        assertEquals("A website", siteName(""))
    }

    @Test
    fun aTapIsGoodForOneDownload() {
        val taps = Taps()
        assertFalse(taps.use(5))
        taps.tapped(1000)
        assertTrue(taps.use(2000))
        assertFalse(taps.use(2001))
        taps.tapped(3000)
        assertFalse("too long ago", taps.use(20_000))
        val opened = Taps()
        taps.tapped(30_000)
        taps.moveTo(opened)
        assertFalse(taps.use(30_001))
        assertTrue(opened.use(30_001))
    }

    @Test
    fun codeThatNamesAFileLeadsToIt() {
        val named = { code: String -> fileNamed(code, "/home/me/app") }
        assertEquals("dist/Tive-0.1.0.apk", named("dist/Tive-0.1.0.apk"))
        assertEquals("src/main.rs", named("/home/me/app/src/main.rs:12"))
        assertEquals("README.md", named("./README.md"))
        assertEquals("/tmp/film.mp4", named("/tmp/film.mp4"))
        assertEquals("~/renders/a.png", named("~/renders/a.png"))
        assertEquals("C:\\a\\b.txt", named("C:\\a\\b.txt"))
        listOf("console.log(x)", "foo.bar", "0.1.0", "cargo test", "//a.example/b.txt", "../secret.txt", "https://a.example/b.html", "*.rs").forEach {
            assertNull(it, named(it))
        }
    }

    @Test
    fun linksToFilesAreNotOfTheWeb() {
        val linked = { link: String -> fileLinked(link, "/home/me/app") }
        assertEquals("/tmp/my film.mp4", linked("file:///tmp/my%20film.mp4"))
        assertEquals("src/main.rs", linked("src/main.rs#L12"))
        assertEquals("docs/a.md", linked("/home/me/app/docs/a.md:3"))
        listOf("https://a.example/b.html", "#top", "mailto:a@b.example", "javascript://x/a.js").forEach { assertNull(it, linked(it)) }
    }

    @Test
    fun aRefusalIsOneInAnyWords() {
        listOf("No", "Deny", "Don't allow", "Don’t allow", "Reject", "No, and tell it why").forEach { assertTrue(it, refuses(it)) }
        listOf("Allow once", "Always allow", "Yes", "Trust this folder", "Node", "Notify me").forEach { assertFalse(it, refuses(it)) }
    }
}
