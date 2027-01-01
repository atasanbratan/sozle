package org.sozle

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.view.HapticFeedbackConstants
import android.view.View
import android.widget.Button
import android.widget.TextView
import kotlin.concurrent.thread
import kotlin.math.log10
import kotlin.math.sqrt

private const val RATE = 16_000
private const val MAX_SECONDS = 600 // a forgotten recording stops (and is transcribed) here
private const val IDLE_MS = 30_000L

fun prefs(c: Context): SharedPreferences = c.getSharedPreferences("settings", Context.MODE_PRIVATE)

/** One short touch, if the phone is set to give them: the microphone is on, or off again. */
fun buzz(v: View) { v.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP) }

fun micAllowed(c: Context) = c.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

/** Microphone to text. Call it, and get called back, on the main thread. */
class Dictation(private val context: Context, private val ui: Ui) {
    interface Ui {
        /** The microphone is asked for. */
        fun listening()
        /** It is on: now words count. */
        fun hearing()
        /** Loudness, 0..50. */
        fun level(level: Int)
        fun thinking()
        /** The end, also after [cancel]: [text] may be empty, [problem] says why if there is a reason. */
        fun done(text: String, problem: String?)
    }

    private class Take { val id = System.currentTimeMillis(); @Volatile var recording = true; @Volatile var wanted = true }

    private var take: Take? = null
    val busy get() = take != null

    /** Loads the models, so that no dictation waits for them. */
    fun warmUp() {
        main.removeCallbacks(rest)
        thread { runCatching { Core.open(context); Core.get("warm up") } }
        main.postDelayed(rest, IDLE_MS)
    }

    /** Needs [micAllowed]. */
    fun start() {
        if (busy) return
        val t = Take()
        take = t
        fun post(block: () -> Unit) = main.post { if (take === t) block() }
        ui.listening()
        warmUp()
        thread {
            val result = runCatching {
                Core.open(context)
                check(Core.get("ready") == "true") { context.getString(R.string.need_language) }
                Core.get("begin", t.id.toString()) // from here on [cancel] can take it back
                val pcm = record(t, { post { ui.hearing() } }) { post { if (t.recording) ui.level(it) } }
                post { ui.thinking() }
                if (t.wanted) Core.write(pcm, t.id) else ""
            }
            post {
                take = null
                val text = result.getOrDefault("")
                ui.done(text, result.exceptionOrNull()?.message ?: if (text.isEmpty()) context.getString(R.string.no_speech) else null)
            }
        }
    }

    /** Ends the recording and writes it. */
    fun stop() { take?.recording = false }

    /** Throws the recording away, and the text if it is written already. */
    fun cancel() {
        val t = take ?: return
        t.wanted = false
        t.recording = false
        take = null
        val problem = runCatching { Core.open(context); Core.get("delete", t.id.toString()) }.exceptionOrNull()
        ui.done("", problem?.message ?: context.getString(R.string.cancelled))
    }

    @SuppressLint("MissingPermission") // checked in start()
    private fun record(t: Take, onStart: () -> Unit, onLevel: (Int) -> Unit): FloatArray {
        val encoding = AudioFormat.ENCODING_PCM_FLOAT
        val min = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, encoding)
        val mic = AudioRecord(MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE, AudioFormat.CHANNEL_IN_MONO, encoding, maxOf(min, RATE * 4))
        try {
            check(mic.state == AudioRecord.STATE_INITIALIZED) { context.getString(R.string.no_mic) }
            mic.startRecording()
            check(mic.recordingState == AudioRecord.RECORDSTATE_RECORDING) { context.getString(R.string.no_mic) }
            var pcm = FloatArray(RATE * 30)
            var n = 0
            while (t.recording && n < RATE * MAX_SECONDS) {
                val step = RATE / 20
                if (n + step > pcm.size) pcm = pcm.copyOf(pcm.size * 2)
                val got = mic.read(pcm, n, step, AudioRecord.READ_BLOCKING)
                if (got <= 0) break // the microphone went away: keep what was said
                if (n == 0) onStart()
                var sum = 0f
                for (i in n until n + got) sum += pcm[i] * pcm[i]
                n += got
                onLevel((20 * log10(sqrt(sum / got) + 1e-6f) + 60).toInt().coerceIn(0, 50)) // -60 dB .. -10 dB
            }
            return pcm.copyOf(n)
        } finally {
            mic.release()
        }
    }
}

/** The models take about 100 MB: they leave the memory when nobody has spoken for a while. */
private val rest = Runnable { thread { runCatching { Core.get("rest") } } }

/** The Speak button, its status line and waves (layout/speak.xml), for the app and the keyboard. */
class SpeakPanel(private val root: View, needMic: () -> Unit, needLanguage: () -> Unit, private val onText: (String) -> Unit) : Dictation.Ui {
    private val status: TextView = root.findViewById(R.id.status)
    private val wave: Wave = root.findViewById(R.id.wave)
    private val button: Button = root.findViewById(R.id.speak)
    val dictation = Dictation(root.context, this)

    init {
        button.setOnClickListener {
            if (dictation.busy) dictation.stop() else if (!ready()) needLanguage() else if (micAllowed(root.context)) dictation.start() else needMic()
        }
        dictation.warmUp()
        refresh()
    }

    private fun ready() = runCatching { Core.open(root.context); Core.get("ready") }.getOrNull() == "true"

    /** Says what can be done now. */
    fun refresh() {
        if (dictation.busy) return
        val ready = ready()
        val action = if (ready) R.string.speak else if (Downloads.problem != null) R.string.try_again else R.string.choose_language
        show(if (ready) R.string.ready else R.string.need_language, action, listening = false)
        if (!ready) Downloads.state(root.context)?.let { status.text = it }
    }

    override fun listening() = show(R.string.starting, R.string.stop, listening = true)

    override fun hearing() {
        buzz(root)
        status.setText(R.string.listening)
    }

    override fun level(level: Int) = wave.add(level)

    override fun thinking() {
        buzz(root)
        show(R.string.writing, R.string.speak, listening = false)
        button.isEnabled = false
        button.alpha = .5f
    }

    override fun done(text: String, problem: String?) {
        refresh()
        button.isEnabled = true
        button.alpha = 1f
        if (problem != null) status.text = problem
        if (text.isNotEmpty()) onText(text)
        dictation.warmUp()
    }

    private fun show(state: Int, action: Int, listening: Boolean) {
        status.setText(state)
        button.setText(action)
        button.backgroundTintList = root.context.getColorStateList(if (listening) R.color.stop else R.color.accent)
        wave.clear()
        wave.visibility = if (listening) View.VISIBLE else View.INVISIBLE // keeps its place, so that the button never moves
        root.keepScreenOn = listening
    }
}
