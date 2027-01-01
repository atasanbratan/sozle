package org.sozle

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import android.view.View
import android.widget.EditText
import android.widget.PopupMenu
import android.widget.TextView

private const val DICTATE = 0
private const val BUBBLE = 1

class MainActivity : Activity() {
    private lateinit var text: EditText
    private lateinit var panel: SpeakPanel

    override fun attachBaseContext(c: Context) = super.attachBaseContext(speaking(c))

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.main)
        text = findViewById(R.id.text)
        text.setText(prefs(this).getString("text", ""))
        text.setSelection(text.length()) // continue after the old text
        Core.open(this)
        panel = SpeakPanel(findViewById(android.R.id.content), { askMic(DICTATE) }, { open(Page.LANGUAGES) }, ::insert)

        findViewById<View>(R.id.history).setOnClickListener { open(Page.HISTORY) }
        findViewById<View>(R.id.more).setOnClickListener(::more)
        // the writing space comes first when the keyboard leaves little
        val (root, actions) = findViewById<View>(R.id.root) to findViewById<View>(R.id.actions)
        root.addOnLayoutChangeListener { _, _, top, _, bottom, _, _, _, _ ->
            val tight = bottom - top < 300 * resources.displayMetrics.density * resources.configuration.fontScale
            val want = if (tight) View.GONE else View.VISIBLE
            if (actions.visibility != want) root.post { actions.visibility = want }
        }
        if (state == null && Core.get("ready") != "true") open(Page.LANGUAGES)
        findViewById<View>(R.id.copy).setOnClickListener {
            getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(getString(R.string.app), text.text.toString()))
        }
        findViewById<View>(R.id.share).setOnClickListener {
            startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text.text.toString()), null))
        }
    }

    private fun more(button: View) {
        val actions = listOf<Pair<Int, () -> Unit>>(
            R.string.words to { open(Page.WORDS) },
            R.string.languages to { open(Page.LANGUAGES) },
            R.string.bubble to { if (micAllowed(this)) explainBubble() else askMic(BUBBLE) },
            R.string.keyboard to { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) },
            R.string.app_language to ::language,
            R.string.clear to ::clear,
        )
        PopupMenu(this, button).apply {
            actions.forEachIndexed { i, (name) -> menu.add(0, i, i, name).isEnabled = name != R.string.clear || text.text.isNotEmpty() }
            setOnMenuItemClickListener { actions[it.itemId].second(); true }
        }.show()
    }

    private fun language() {
        val of = listOf("" to getString(R.string.system), "en" to "English", "ru" to "Русский", "tk" to "Türkmençe")
        AlertDialog.Builder(this).setTitle(R.string.app_language).setNegativeButton(R.string.cancel, null)
            .setSingleChoiceItems(of.map { it.second }.toTypedArray(), of.indexOfFirst { it.first == prefs(this).getString("language", "") }) { d, i ->
                d.dismiss()
                prefs(this).edit().putString("language", of[i].first).apply()
                recreate()
            }.show()
    }

    private fun clear() {
        AlertDialog.Builder(this).setMessage(R.string.clear_ask)
            .setPositiveButton(R.string.clear) { _, _ -> text.text.clear(); save() }
            .setNegativeButton(R.string.cancel, null).show()
    }

    private fun open(page: Page) = startActivity(Intent(this, ListActivity::class.java).putExtra("page", page.name))

    /** At the cursor, replacing a selection, with spaces where needed. */
    private fun insert(said: String) {
        val t = text.text
        val start = text.selectionStart.coerceAtLeast(0)
        val end = text.selectionEnd.coerceAtLeast(start)
        val before = if (start > 0 && !t[start - 1].isWhitespace()) " " else ""
        t.replace(start, end, before + said)
        save()
    }

    private fun save() = prefs(this).edit().putString("text", text.text.toString()).apply()

    private fun askMic(then: Int) = requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), then)

    private fun openAppInfo() = startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))

    private fun explainBubble() {
        AlertDialog.Builder(this).setTitle(R.string.bubble).setMessage(R.string.bubble_how)
            .setPositiveButton(R.string.bubble_open) { _, _ -> startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)) }
            .setNeutralButton(R.string.bubble_blocked) { _, _ -> openAppInfo() }
            .setNegativeButton(R.string.cancel, null).show()
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        if (micAllowed(this)) return if (code == BUBBLE) explainBubble() else panel.dictation.start()
        findViewById<TextView>(R.id.status).setText(R.string.need_mic)
        // refused for good: Android no longer asks, only its settings page can allow it
        if (results.firstOrNull() == PackageManager.PERMISSION_DENIED && !shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO))
            openAppInfo()
    }

    private val refresh = { panel.refresh() }

    override fun onStart() {
        super.onStart()
        Downloads.onChange.add(refresh)
        refresh()
    }

    override fun onPause() {
        super.onPause()
        save()
    }

    override fun onStop() {
        super.onStop()
        Downloads.onChange.remove(refresh)
        panel.dictation.stop() // Android mutes the microphone in the background; what was said is still written
    }
}
