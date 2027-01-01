package org.sozle

import android.content.Intent
import android.inputmethodservice.InputMethodService
import android.view.ContextThemeWrapper
import android.view.KeyEvent
import android.view.View

/** Dictates into any app. */
class VoiceKeyboard : InputMethodService() {
    private var dictation: Dictation? = null

    override fun onCreateInputView(): View {
        dictation?.cancel()
        val v = View.inflate(ContextThemeWrapper(this, R.style.App), R.layout.keyboard, null)
        dictation = SpeakPanel(v, { startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }) {
            currentInputConnection?.commitText(it, 1)
        }.dictation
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

    /** Leaving the text field drops the recording, so it can never land in another one. */
    override fun onFinishInput() {
        super.onFinishInput()
        dictation?.cancel()
    }

    override fun onEvaluateFullscreenMode() = false
}
