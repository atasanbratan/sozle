package org.sozle

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import android.view.View
import android.widget.EditText
import android.widget.TextView

private const val DICTATE = 0
private const val BUBBLE = 1

class MainActivity : Activity() {
    private lateinit var text: EditText
    private lateinit var dictation: Dictation

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.main)
        text = findViewById(R.id.text)
        text.setText(prefs(this).getString("text", ""))
        text.setSelection(text.length()) // continue after the old text
        dictation = SpeakPanel(findViewById(android.R.id.content), { askMic(DICTATE) }, ::insert).dictation

        for ((button, page) in listOf(R.id.history to Page.HISTORY, R.id.words to Page.WORDS, R.id.languages to Page.LANGUAGES))
            findViewById<View>(button).setOnClickListener { open(page) }
        Core.open(this)
        if (state == null && Core.get("ready") != "true") open(Page.LANGUAGES)
        findViewById<View>(R.id.copy).setOnClickListener {
            getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(getString(R.string.app), text.text.toString()))
        }
        findViewById<View>(R.id.share).setOnClickListener {
            startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text.text.toString()), null))
        }
        findViewById<View>(R.id.clear).setOnClickListener {
            if (text.text.isNotEmpty()) AlertDialog.Builder(this).setMessage(R.string.clear_ask)
                .setPositiveButton(R.string.clear) { _, _ -> text.text.clear(); save() }
                .setNegativeButton(android.R.string.cancel, null).show()
        }
        findViewById<View>(R.id.bubble).setOnClickListener { if (micAllowed(this)) explainBubble() else askMic(BUBBLE) }
        findViewById<View>(R.id.keyboard).setOnClickListener { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }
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
            .setNegativeButton(android.R.string.cancel, null).show()
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        if (micAllowed(this)) return if (code == BUBBLE) explainBubble() else dictation.start()
        findViewById<TextView>(R.id.status).setText(R.string.need_mic)
        // refused for good: Android no longer asks, only its settings page can allow it
        if (results.firstOrNull() == PackageManager.PERMISSION_DENIED && !shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO))
            openAppInfo()
    }

    override fun onPause() {
        super.onPause()
        save()
    }

    override fun onStop() {
        super.onStop()
        dictation.stop() // Android mutes the microphone in the background; what was said is still written
    }
}
