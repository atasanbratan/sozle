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

    override fun onCreateInputView(): View {
        panel?.dictation?.cancel()
        val v = View.inflate(ContextThemeWrapper(this, R.style.App), R.layout.keyboard, null)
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
        if (!restarting) panel?.refresh() // a language may have arrived
    }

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
