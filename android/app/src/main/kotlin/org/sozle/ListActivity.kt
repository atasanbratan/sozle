package org.sozle

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.res.Resources
import android.os.Bundle
import android.text.format.DateUtils
import android.view.View
import android.view.ViewGroup
import android.widget.BaseAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.ListView
import android.widget.ProgressBar
import android.widget.Switch
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import kotlin.concurrent.thread

enum class Page(val title: Int, val about: Int) {
    HISTORY(R.string.history, R.string.history_about),
    WORDS(R.string.words, R.string.words_about),
    LANGUAGES(R.string.languages, R.string.languages_about),
}

/** One row of any list. */
private class Row(val title: String, val more: String = "", val on: Boolean? = null, val id: String = "", val action: Pair<Int, () -> Unit>? = null, val click: () -> Unit)

/** History, words or languages: a list with a search field. */
class ListActivity : Activity() {
    private lateinit var page: Page
    private lateinit var status: TextView
    private lateinit var find: EditText
    private var all = listOf<Row>()
    private var rows = listOf<Row>()
    /** The entry being written again. */
    private var writing: String? = null
    private lateinit var extra: Button

    override fun attachBaseContext(c: Context) = super.attachBaseContext(speaking(c))

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        page = Page.valueOf(intent.getStringExtra("page")!!)
        setContentView(R.layout.list)
        findViewById<TextView>(R.id.title).setText(page.title)
        findViewById<TextView>(R.id.about).setText(page.about)
        findViewById<View>(R.id.back).setOnClickListener { finish() }
        status = findViewById(R.id.status)
        find = findViewById(R.id.find)
        find.addTextChangedListener(object : android.text.TextWatcher {
            override fun afterTextChanged(s: android.text.Editable?) = filter()
            override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
            override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
        })
        extra = findViewById<Button>(R.id.extra)
        when (page) {
            Page.HISTORY -> { extra.setText(R.string.delete_all); extra.setOnClickListener { ask(R.string.delete_all_ask) { Core.get("clear") } } }
            Page.WORDS -> { extra.setText(R.string.add_word); extra.setOnClickListener { editWord() } }
            Page.LANGUAGES -> { extra.setText(R.string.try_again); extra.setOnClickListener { Downloads.start() } }
        }
        findViewById<Button>(R.id.keep).apply { visibility = if (page == Page.HISTORY) View.VISIBLE else View.GONE; setOnClickListener { keep() } }
        findViewById<ListView>(R.id.list).adapter = adapter
        Core.open(this)
        load()
    }

    override fun onStart() {
        super.onStart()
        if (page != Page.LANGUAGES) return
        Downloads.onChange.add(download)
        if (Core.list("missing").isNotEmpty()) Downloads.start()
        download()
    }

    override fun onStop() {
        super.onStop()
        Downloads.onChange.remove(download)
    }

    private fun load() {
        all = when (page) {
            Page.HISTORY -> Core.list("history").map { it as JSONArray }.map { e ->
                val (id, text, lang) = listOf(e.getString(0), e.getString(1), e.getString(2))
                val time = DateUtils.getRelativeDateTimeString(this, e.getLong(0), DateUtils.MINUTE_IN_MILLIS, DateUtils.WEEK_IN_MILLIS, 0)
                val recording = e.getBoolean(3)
                val title = if (id == writing) getString(R.string.writing) else text.ifEmpty { getString(R.string.not_written) }
                val action = if (id == writing) null else if (text.isNotEmpty()) R.string.copy to { copy(text) } else if (recording) R.string.try_again to { again(id) } else null
                Row(title, listOf(time, lang).filter { it.isNotEmpty() }.joinToString(", "), action = action) { if (id != writing) entry(id, text, recording) }
            }
            Page.WORDS -> Core.list("words").map { it as JSONObject }.reversed().map { w ->
                val (word, heard) = w.getString("text") to w.getJSONArray("heard").let { a -> List(a.length()) { a.getString(it) } }
                Row(word, if (heard.isEmpty()) "" else getString(R.string.instead_of, heard.joinToString(", "))) {
                    choose(R.string.edit to { editWord(word, heard.joinToString(", ")) }, R.string.delete to { ask(R.string.remove_ask) { Core.get("remove word", word) } })
                }
            }
            Page.LANGUAGES -> {
                // those in use on top, at first those of the phone; while the page is open nothing moves
                val order = all.map { it.id }
                val locales = Resources.getSystem().configuration.locales
                val mine = if (Core.get("ready") == "true") listOf() else List(locales.size()) { locales[it].language }
                val now = Core.list("languages").map { it as JSONArray }.map { l ->
                    val (code, english, native) = listOf(l.getString(0), l.getString(1), l.getString(2))
                    val on = l.getBoolean(3)
                    val state = if (l.getBoolean(4)) "" else if (on) getString(R.string.not_here) else getString(R.string.mb, (l.getLong(5) + 999_999) / 1_000_000)
                    Row(native, listOf(if (native == english) "" else english, state).filter { it.isNotEmpty() }.joinToString(", "), on, code) {
                        attempt { Core.get("choose", code, (!on).toString()) }
                        if (!on) Downloads.start()
                        download()
                    }
                }
                if (order.isEmpty()) now.sortedByDescending { it.on == true || it.id in mine } else now.sortedBy { order.indexOf(it.id) }
            }
        }
        if (page == Page.HISTORY) {
            extra.visibility = if (all.isEmpty()) View.GONE else View.VISIBLE
            val (days, recordings) = kept()
            findViewById<TextView>(R.id.about).text = listOf(
                getString(R.string.history_about),
                if (days == 0) getString(R.string.texts_always) else getString(R.string.texts_days, days),
                if (recordings == 0) getString(R.string.recordings_none) else getString(R.string.recordings_last, recordings),
            ).joinToString(" ")
        }
        filter()
    }

    private fun kept() = Core.list("keep").map { it as Int }

    /** How long texts and recordings stay. */
    private fun keep() {
        val (days, recordings) = kept()
        fun pick(title: Int, now: Int, of: List<Pair<Int, String>>, set: (Int) -> Unit) {
            AlertDialog.Builder(this).setTitle(title).setNegativeButton(R.string.cancel, null)
                .setSingleChoiceItems(of.map { it.second }.toTypedArray(), of.indexOfFirst { it.first == now }) { d, i -> d.dismiss(); attempt { set(of[i].first) } }.show()
        }
        choose(
            R.string.keep_texts to { pick(R.string.keep_texts, days, listOf(0 to getString(R.string.always), 30 to getString(R.string.days, 30), 7 to getString(R.string.days, 7))) { Core.get("keep", "$it", "$recordings") } },
            R.string.keep_recordings to { pick(R.string.keep_recordings, recordings, listOf(10 to getString(R.string.last, 10), 50 to getString(R.string.last, 50), 0 to getString(R.string.none))) { Core.get("keep", "$days", "$it") } },
        )
    }

    /** Does it, shows the new list, and says if it failed. */
    private fun attempt(act: () -> Unit) {
        val problem = runCatching(act).exceptionOrNull()
        load()
        if (problem != null) status.text = problem.message
    }

    private fun choose(vararg actions: Pair<Int, () -> Unit>) {
        AlertDialog.Builder(this).setItems(actions.map { getString(it.first) }.toTypedArray()) { _, i -> actions[i].second() }.show()
    }

    private fun copy(text: String) = getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(getString(R.string.app), text))

    private fun filter() {
        val want = find.text.toString().trim()
        rows = all.filter { it.title.contains(want, true) || it.more.contains(want, true) || it.id.equals(want, true) }
        adapter.notifyDataSetChanged()
        if (page == Page.LANGUAGES) download() else status.text = if (rows.isEmpty()) getString(if (all.isEmpty()) R.string.nothing_yet else R.string.nothing_found) else ""
    }

    private var wasDownloading = false
    private val download: () -> Unit = {
        val bar = findViewById<ProgressBar>(R.id.progress)
        bar.visibility = if (Downloads.progress == null) View.GONE else View.VISIBLE
        val (here, whole) = Downloads.progress ?: (0L to 0L)
        bar.progress = (here * 100 / maxOf(whole, 1)).toInt()
        status.text = if (rows.isEmpty()) getString(R.string.no_language) else Downloads.state(this)
            ?: getString(if (Core.get("ready") == "true") R.string.languages_ready else R.string.need_language)
        extra.visibility = if (Downloads.problem == null) View.GONE else View.VISIBLE
        val over = wasDownloading && Downloads.progress == null
        wasDownloading = Downloads.progress != null
        if (over) load() // its rows say what is here
    }

    private fun entry(id: String, text: String, recording: Boolean) {
        val actions = buildList {
            if (text.isNotEmpty()) add(R.string.copy to { copy(text) })
            if (recording) add((if (text.isEmpty()) R.string.try_again else R.string.write_again) to { again(id) })
            add(R.string.delete to { ask(R.string.delete_ask) { Core.get("delete", id) } })
        }
        choose(*actions.toTypedArray())
    }

    private fun again(id: String) {
        if (writing != null) return
        writing = id
        load()
        thread {
            val problem = runCatching { Core.get("again", id).ifEmpty { error(getString(R.string.no_speech)) } }.exceptionOrNull()
            main.post { writing = null; load(); if (problem != null) status.text = problem.message }
        }
    }

    /** Adds a word, or changes [old]. */
    private fun editWord(old: String = "", oldHeard: String = "") {
        val form = layoutInflater.inflate(R.layout.word, null)
        val (word, heard) = form.findViewById<EditText>(R.id.word) to form.findViewById<EditText>(R.id.heard)
        word.setText(old)
        heard.setText(oldHeard)
        val dialog = AlertDialog.Builder(this).setTitle(if (old.isEmpty()) R.string.add_word else R.string.edit).setView(form)
            .setNegativeButton(R.string.cancel, null).setPositiveButton(if (old.isEmpty()) R.string.add else R.string.save, null).show()
        // not the builder's listener: that one closes the form also when something is wrong
        dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
            val problem = runCatching { Core.get("set word", old, word.text.toString(), heard.text.toString()) }.exceptionOrNull()
            if (problem == null) { dialog.dismiss(); load() } else { word.error = problem.message; word.requestFocus() }
        }
    }

    private fun ask(question: Int, yes: () -> Unit) {
        AlertDialog.Builder(this).setMessage(question).setNegativeButton(R.string.cancel, null).setPositiveButton(R.string.delete) { _, _ -> attempt(yes) }.show()
    }

    private val adapter = object : BaseAdapter() {
        override fun getCount() = rows.size
        override fun getItem(i: Int) = rows[i]
        override fun getItemId(i: Int) = i.toLong()
        override fun getView(i: Int, old: View?, parent: ViewGroup): View {
            val v = old ?: layoutInflater.inflate(R.layout.row, parent, false)
            val row = rows[i]
            v.findViewById<TextView>(R.id.row_title).text = row.title
            v.findViewById<TextView>(R.id.row_more).apply { text = row.more; visibility = if (row.more.isEmpty()) View.GONE else View.VISIBLE }
            v.findViewById<Switch>(R.id.row_switch).apply { visibility = if (row.on == null) View.GONE else View.VISIBLE; isChecked = row.on == true }
            v.findViewById<Button>(R.id.row_action).apply {
                visibility = if (row.action == null) View.GONE else View.VISIBLE
                row.action?.let { (name, act) -> setText(name); setOnClickListener { act() } }
            }
            v.setOnClickListener { row.click() }
            return v
        }
    }
}
