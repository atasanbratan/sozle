package org.sozle

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.os.Bundle
import android.text.format.DateUtils
import android.view.View
import android.view.ViewGroup
import android.widget.BaseAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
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
private class Row(val title: String, val more: String = "", val on: Boolean? = null, val id: String = "", val click: () -> Unit)

/** History, words or languages: a list with a search field. */
class ListActivity : Activity() {
    private lateinit var page: Page
    private lateinit var status: TextView
    private lateinit var find: EditText
    private var all = listOf<Row>()
    private var rows = listOf<Row>()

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
        val extra = findViewById<Button>(R.id.extra)
        when (page) {
            Page.HISTORY -> { extra.setText(R.string.delete_all); extra.setOnClickListener { ask(R.string.delete_all_ask) { Core.get("clear") } } }
            Page.WORDS -> { extra.setText(R.string.add_word); extra.setOnClickListener { addWord() } }
            Page.LANGUAGES -> extra.visibility = View.GONE
        }
        findViewById<ListView>(R.id.list).adapter = adapter
        Core.open(this)
        load()
    }

    override fun onStart() {
        super.onStart()
        if (page != Page.LANGUAGES) return
        Downloads.onChange = ::download
        if (Core.list("missing").isNotEmpty()) Downloads.start()
        download()
    }

    override fun onStop() {
        super.onStop()
        Downloads.onChange = null
    }

    private fun load() {
        all = when (page) {
            Page.HISTORY -> Core.list("history").map { it as JSONArray }.map { e ->
                val (id, text, lang) = listOf(e.getString(0), e.getString(1), e.getString(2))
                val time = DateUtils.getRelativeDateTimeString(this, e.getLong(0), DateUtils.MINUTE_IN_MILLIS, DateUtils.WEEK_IN_MILLIS, 0)
                Row(text.ifEmpty { getString(R.string.not_written) }, listOf(time, lang).filter { it.isNotEmpty() }.joinToString(", ")) { entry(id, text, e.getBoolean(3)) }
            }
            Page.WORDS -> Core.list("words").map { it as JSONObject }.reversed().map { w ->
                val (word, heard) = w.getString("text") to w.getJSONArray("heard").let { a -> List(a.length()) { a.getString(it) } }
                Row(word, if (heard.isEmpty()) "" else getString(R.string.instead_of, heard.joinToString(", "))) { ask(R.string.remove_ask) { Core.get("remove word", word) } }
            }
            Page.LANGUAGES -> {
                // those in use on top; while the page is open nothing moves
                val order = all.map { it.id }
                val now = Core.list("languages").map { it as JSONArray }.map { l ->
                    val (code, english, native) = listOf(l.getString(0), l.getString(1), l.getString(2))
                    val on = l.getBoolean(3)
                    Row(native, if (native == english) "" else english, on, code) { Core.get("choose", code, (!on).toString()); load(); if (!on) Downloads.start() else download() }
                }
                if (order.isEmpty()) now.sortedByDescending { it.on } else now.sortedBy { order.indexOf(it.id) }
            }
        }
        filter()
    }

    private fun filter() {
        val want = find.text.toString().trim()
        rows = all.filter { it.title.contains(want, true) || it.more.contains(want, true) }
        adapter.notifyDataSetChanged()
        if (page != Page.LANGUAGES) status.text = if (rows.isEmpty()) getString(if (all.isEmpty()) R.string.nothing_yet else R.string.nothing_found) else ""
    }

    private fun download() {
        val bar = findViewById<ProgressBar>(R.id.progress)
        bar.visibility = if (Downloads.progress == null) View.GONE else View.VISIBLE
        bar.progress = Downloads.progress ?: 0
        status.text = Downloads.problem?.let { getString(R.string.download_failed, it) } ?: getString(if (Downloads.progress != null) R.string.downloading else if (Core.get("ready") == "true") R.string.languages_ready else R.string.need_language)
        status.setOnClickListener(if (Downloads.problem == null) null else View.OnClickListener { Downloads.start() })
    }

    private fun entry(id: String, text: String, recording: Boolean) {
        val actions = buildList {
            if (text.isNotEmpty()) add(R.string.copy to { getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(getString(R.string.app), text)) })
            if (recording) add(R.string.write_again to { again(id) })
            add(R.string.delete to { Core.get("delete", id); load() })
        }
        AlertDialog.Builder(this).setItems(actions.map { getString(it.first) }.toTypedArray()) { _, i -> actions[i].second() }.show()
    }

    private fun again(id: String) {
        status.setText(R.string.thinking)
        thread {
            val problem = runCatching { Core.get("again", id).ifEmpty { error(getString(R.string.no_speech)) } }.exceptionOrNull()
            main.post { load(); if (problem != null) status.text = problem.message }
        }
    }

    private fun addWord() {
        val fields = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; val p = (20 * resources.displayMetrics.density).toInt(); setPadding(p, p / 2, p, 0) }
        val word = EditText(this).apply { setHint(R.string.word); setSingleLine() }
        val heard = EditText(this).apply { setHint(R.string.heard_as); setSingleLine() }
        fields.addView(word)
        fields.addView(heard)
        AlertDialog.Builder(this).setTitle(R.string.add_word).setView(fields).setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(R.string.add) { _, _ ->
                val problem = runCatching { Core.get("add word", word.text.toString(), heard.text.toString()) }.exceptionOrNull()
                load()
                if (problem != null) status.text = problem.message
            }.show()
    }

    private fun ask(question: Int, yes: () -> Unit) {
        AlertDialog.Builder(this).setMessage(question).setNegativeButton(android.R.string.cancel, null).setPositiveButton(R.string.delete) { _, _ -> yes(); load() }.show()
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
            v.setOnClickListener { row.click() }
            return v
        }
    }
}
