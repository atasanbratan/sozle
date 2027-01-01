package org.sozle

import android.content.Context
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import org.json.JSONArray
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.Locale
import kotlin.concurrent.thread

/** The part that all sözle apps share, in android/engine: settings, words, history and recognition. */
object Core {
    init { System.loadLibrary("sozle") }

    @Volatile private var opened = false

    /** Throws with a reason to show. What can be asked is in android/engine/src/lib.rs. */
    @JvmStatic private external fun ask(what: String, args: Array<String>): String
    @JvmStatic external fun write(pcm: FloatArray, id: Long): String

    @Synchronized fun open(c: Context) {
        ask("speak", arrayOf(speaking(c.applicationContext).getString(R.string.code)))
        if (!opened) ask("open", arrayOf(c.filesDir.path))
        opened = true
    }

    fun get(what: String, vararg args: String) = ask(what, arrayOf(*args))
    fun list(what: String) = JSONArray(get(what)).let { a -> List(a.length()) { a.get(it) } }
}

/** [c] in the language chosen for the app; the system's if none is chosen. */
fun speaking(c: Context): Context {
    val code = prefs(c).getString("language", "")!!
    val it = if (code.isEmpty()) c else c.createConfigurationContext(Configuration().apply { setLocale(Locale.forLanguageTag(code)) })
    Locale.setDefault(it.resources.configuration.locales[0]) // the one that dates are written in
    return it
}

val main = Handler(Looper.getMainLooper())

/** Gets the chosen languages, in the background. The only use of the internet. */
object Downloads {
    /** Told on the main thread about every change. */
    val onChange = mutableSetOf<() -> Unit>()
    /** Bytes here, and all; null: nothing to do, or [problem]. */
    var progress: Pair<Long, Long>? = null
        private set
    var problem: String? = null
        private set

    /** What to tell the user about it; null: nothing. */
    fun state(c: Context): String? = progress?.let { (here, all) ->
        if (all == 0L) c.getString(R.string.connecting) else c.getString(R.string.downloading, here / 1_000_000, all / 1_000_000)
    } ?: problem?.let { c.getString(R.string.download_failed, it) }

    fun start() {
        if (progress != null) return
        progress = 0L to 0L
        problem = null
        thread {
            val result = runCatching {
                var done = 0L
                while (true) {
                    val left = Core.list("missing").map { it as JSONArray }
                    val next = left.firstOrNull() ?: break
                    val to = File(next.getString(2))
                    // continues an interrupted download, for as long as something arrives
                    while (true) {
                        val before = to.length()
                        val failed = runCatching { fetch(next.getString(0), next.getString(1), to, done, done + left.sumOf { it.getLong(3) }) }.exceptionOrNull() ?: break
                        if (to.length() <= before) throw failed
                    }
                    Core.get("install", next.getString(0)) // checks that the file is the right one
                    to.delete() // still there only if the language was dropped meanwhile
                    done += next.getLong(3)
                }
            }
            tell { progress = null; problem = result.exceptionOrNull()?.let { it.message ?: it.toString() } }
        }
        onChange.toList().forEach { it() }
    }

    /** Returns early if the language is not wanted any more. */
    private fun fetch(name: String, from: String, to: File, done: Long, all: Long) {
        val c = URL(from).openConnection() as HttpURLConnection
        c.connectTimeout = 15_000
        c.readTimeout = 30_000
        var here = to.length()
        if (here > 0) c.setRequestProperty("Range", "bytes=$here-")
        try {
            if (c.responseCode == 416) return // it was complete
            if (c.responseCode != 206) here = 0
            c.inputStream.use { input ->
                FileOutputStream(to, here > 0).use { out ->
                    val part = ByteArray(1 shl 16)
                    var got = done + here
                    var shown = -1L
                    while (true) {
                        val n = input.read(part)
                        if (n < 0) break
                        out.write(part, 0, n)
                        got += n
                        val mb = got / 1_000_000
                        if (mb == shown) continue
                        shown = mb
                        val now = got
                        tell { progress = now to all }
                        if (Core.list("missing").none { (it as JSONArray).getString(0) == name }) return
                    }
                }
            }
        } finally {
            c.disconnect()
        }
    }

    private fun tell(change: () -> Unit) = main.post { change(); onChange.toList().forEach { it() } }.let {}
}
