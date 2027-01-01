package org.sozle

import android.content.Intent
import android.inputmethodservice.InputMethodService
import android.view.ContextThemeWrapper
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.EditorInfo

/** Dictates into any app. */
class VoiceKeyboard : InputMethodService() {
    private var panel: SpeakPanel? = null
    private var language = ""

    override fun onCreateInputView(): View {
        panel?.dictation?.cancel()
        language = code()
        val v = View.inflate(ContextThemeWrapper(speaking(this), R.style.App), R.layout.keyboard, null)
        val app = { startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        panel = SpeakPanel(v, app, app) { currentInputConnection?.commitText(it, 1) }
        v.findViewById<View>(R.id.switch_keyboard).setOnClickListener {
            if (!switchToPreviousInputMethod()) switchToNextInputMethod(false)
        }
        v.findViewById<View>(R.id.space).setOnClickListener { currentInputConnection?.commitText(" ", 1) }
        v.findViewById<View>(R.id.delete).setOnClickListener { sendDownUpKeyEvents(KeyEvent.KEYCODE_DEL) }
        v.findViewById<View>(R.id.enter).setOnClickListener {
            if (!sendDefaultEditorAction(true)) currentInputConnection?.commitText("\n", 1)
        }
        return v
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        if (!restarting && language != code()) setInputView(onCreateInputView())
        else if (!restarting) panel?.refresh() // a language may have arrived
    }

    /** The language the app is in now: this service outlives a change of it. */
    private fun code() = speaking(this).getString(R.string.code)

    /** A hidden keyboard must not listen. */
    override fun onFinishInputView(finishingInput: Boolean) {
        super.onFinishInputView(finishingInput)
        panel?.dictation?.cancel()
    }

    /** Leaving the text field drops the recording, so it can never land in another one. */
    override fun onFinishInput() {
        super.onFinishInput()
        panel?.dictation?.cancel()
    }

    override fun onEvaluateFullscreenMode() = false
}
