package org.sozle

import android.accessibilityservice.AccessibilityService
import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.Point
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.util.AttributeSet
import android.view.ContextThemeWrapper
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import android.widget.ImageButton
import android.widget.TextView
import kotlin.math.abs

private const val HOLD_MS = 250L
private const val MESSAGE_MS = 2500L

/** A bubble above the keyboard, in every app: tap or hold it, speak, and the text goes into the open field. */
class Bubble : AccessibilityService(), Dictation.Ui {
    private lateinit var wm: WindowManager
    private lateinit var root: View
    private lateinit var label: TextView
    private lateinit var cancel: ImageButton
    private lateinit var wave: Wave
    private lateinit var go: ImageButton
    private lateinit var spinner: View
    private lateinit var dictation: Dictation
    private val place = WindowManager.LayoutParams(
        WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
        PixelFormat.TRANSLUCENT,
    ).apply { gravity = Gravity.BOTTOM or Gravity.END }
    private var shown = false
    private var holding = false
    private var keyboardHeight = 0
    /** How far above the keyboard: room for a chat's message box, or where the user dragged it. */
    private var lift = 0
    /** The field the words were spoken for. */
    private var target: AccessibilityNodeInfo? = null
    private val hideLabel = Runnable { label.visibility = View.GONE; update() }

    override fun onServiceConnected() {
        wm = getSystemService(WindowManager::class.java)
        lift = prefs(this).getInt("bubble_lift", dp(72))
        build()
        update()
    }

    private fun build() {
        root = View.inflate(ContextThemeWrapper(speaking(this), R.style.App), R.layout.bubble, null)
        label = root.findViewById(R.id.label)
        cancel = root.findViewById(R.id.cancel)
        wave = root.findViewById(R.id.wave)
        go = root.findViewById(R.id.go)
        spinner = root.findViewById(R.id.spinner)
        dictation = Dictation(root.context, this)
        cancel.setOnClickListener { dictation.cancel() }
        go.setOnClickListener { if (dictation.busy) dictation.stop() else start() }
        go.setOnTouchListener(Touch())
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent) = update()
    override fun onInterrupt() {}

    override fun onDestroy() {
        if (::root.isInitialized) {
            dictation.cancel()
            root.removeCallbacks(hideLabel)
            if (shown) wm.removeView(root)
        }
        super.onDestroy()
    }

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    private fun focusedField() = findFocus(AccessibilityNodeInfo.FOCUS_INPUT)?.takeIf { it.isEditable && !it.isPassword }

    /** Shown while the keyboard is open on a text field, and until a dictation or message is over. */
    private fun update() {
        if (!::root.isInitialized) return
        val keyboard = windows.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }
        if (keyboard != null) {
            val screen = Point().also { @Suppress("DEPRECATION") wm.defaultDisplay.getRealSize(it) }
            keyboardHeight = (screen.y - Rect().also(keyboard::getBoundsInScreen).top).coerceIn(0, screen.y * 2 / 3)
        }
        val show = dictation.busy || label.visibility == View.VISIBLE || keyboard != null && focusedField() != null
        val y = keyboardHeight + lift
        if (show && !shown) {
            // this service outlives a change of the language
            if (root.context.getString(R.string.code) != speaking(this).getString(R.string.code)) build()
            place.y = y
            wm.addView(root, place)
            dictation.warmUp()
        } else if (!show && shown) {
            wm.removeView(root)
        } else if (show && place.y != y) {
            place.y = y
            wm.updateViewLayout(root, place)
        }
        shown = show
    }

    private fun start() {
        if (!micAllowed(this)) return startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        target = focusedField() ?: return
        dictation.start()
    }

    override fun listening() {
        root.removeCallbacks(hideLabel)
        label.visibility = View.GONE
        wave.clear()
        show(working = true, icon = if (holding) R.drawable.face else R.drawable.check, description = R.string.bubble_done, strong = true)
        if (holding) cancel.visibility = View.GONE // the finger is on the bubble: letting go finishes
        root.keepScreenOn = true
    }

    override fun hearing() = buzz(root)

    override fun level(level: Int) = wave.add(level)

    override fun thinking() {
        buzz(root)
        show(working = true, icon = 0, description = R.string.thinking, strong = false)
        wave.faded = true
        spinner.visibility = View.VISIBLE
        go.isEnabled = false
        label.setText(R.string.thinking)
        label.visibility = View.VISIBLE
        root.keepScreenOn = false
    }

    override fun done(text: String, problem: String?) {
        show(working = false, icon = R.drawable.face, description = R.string.bubble_start, strong = false)
        root.keepScreenOn = false
        val message = problem ?: if (text.isEmpty() || type(text)) null else {
            getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(getString(R.string.app), text))
            root.context.getString(R.string.copied)
        }
        target = null
        label.text = message
        label.visibility = if (message == null) View.GONE else View.VISIBLE
        if (message != null) root.postDelayed(hideLabel, MESSAGE_MS)
        update()
    }

    private fun show(working: Boolean, icon: Int, description: Int, strong: Boolean) {
        val extra = if (working) View.VISIBLE else View.GONE
        cancel.visibility = extra
        wave.visibility = extra
        wave.faded = false
        spinner.visibility = View.GONE
        go.isEnabled = true
        go.setImageResource(icon)
        go.contentDescription = root.context.getString(description)
        go.backgroundTintList = getColorStateList(if (strong) R.color.bubble_strong else R.color.bubble)
        go.imageTintList = getColorStateList(if (strong) R.color.bubble else R.color.bubble_ink)
    }

    /** Into the field the words were spoken for, at the cursor. False if that field is gone. */
    private fun type(said: String): Boolean {
        val spokenFor = target ?: return false
        val field = focusedField() ?: return false
        // apps may rebuild a field meanwhile: then it is known by its name in the same window
        val same = field == spokenFor || field.windowId == spokenFor.windowId && field.viewIdResourceName != null && field.viewIdResourceName == spokenFor.viewIdResourceName
        if (!same) return false
        val old = if (field.isShowingHintText) "" else field.text?.toString().orEmpty()
        val from = field.textSelectionStart.takeIf { it in 0..old.length } ?: old.length
        val to = field.textSelectionEnd.takeIf { it in from..old.length } ?: from
        val text = (if (from > 0 && !old[from - 1].isWhitespace()) " " else "") + said
        if (Build.VERSION.SDK_INT >= 33) inputMethod?.currentInputConnection?.let {
            it.commitText(text, 1, null)
            return true
        }
        val all = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, old.replaceRange(from, to, text)) }
        if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, all)) return false
        val cursor = Bundle().apply {
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, from + text.length)
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, from + text.length)
        }
        field.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, cursor)
        return true
    }

    /** Tap: start, and tap again to finish. Hold: speak until released. Drag: move up or down. */
    private inner class Touch : View.OnTouchListener {
        private var downY = 0f
        private var downLift = 0
        private var dragging = false
        private val hold = Runnable {
            holding = true
            start()
            if (!dictation.busy) holding = false
        }

        @SuppressLint("ClickableViewAccessibility") // a tap is performClick
        override fun onTouch(v: View, e: MotionEvent): Boolean {
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downY = e.rawY
                    downLift = lift
                    dragging = false
                    if (!dictation.busy) v.postDelayed(hold, HOLD_MS)
                }
                MotionEvent.ACTION_MOVE -> {
                    val moved = (downY - e.rawY).toInt()
                    if (!dictation.busy && (dragging || abs(moved) > ViewConfiguration.get(v.context).scaledTouchSlop)) {
                        v.removeCallbacks(hold)
                        dragging = true
                        lift = (downLift + moved).coerceIn(0, resources.displayMetrics.heightPixels - keyboardHeight - 2 * v.height)
                        update()
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    v.removeCallbacks(hold)
                    if (holding) {
                        holding = false
                        dictation.stop()
                    } else if (dragging) prefs(v.context).edit().putInt("bubble_lift", lift).apply()
                    else if (e.actionMasked == MotionEvent.ACTION_UP) v.performClick()
                }
            }
            return true
        }
    }
}

/** The last loudness levels as bars, newest in the middle; dots in silence. Its `android:color` is the colour of the bars. */
class Wave(context: Context, attrs: AttributeSet?) : View(context, attrs) {
    private val levels = ArrayDeque<Int>()
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = context.getColor(attrs?.getAttributeResourceValue(ANDROID, "color", 0)?.takeIf { it != 0 } ?: R.color.bubble_ink)
        strokeCap = Paint.Cap.ROUND
        strokeWidth = 2.5f * resources.displayMetrics.density
    }

    var faded = false
        set(value) {
            field = value
            paint.alpha = if (value) 90 else 255
            invalidate()
        }

    fun clear() {
        levels.clear()
        invalidate()
    }

    fun add(level: Int) {
        levels.addFirst(level)
        if (levels.size > BARS / 2 + 1) levels.removeLast()
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val step = width / (BARS + 4f)
        for (i in 0 until BARS) {
            val loud = ((levels.getOrNull(abs(i - BARS / 2)) ?: 0) - 15).coerceAtLeast(0) / 35f // room noise is a dot
            val half = loud * height * .3f + .1f
            val x = width / 2f + (i - BARS / 2) * step
            canvas.drawLine(x, height / 2f - half, x, height / 2f + half, paint)
        }
    }

    private companion object { const val BARS = 11; const val ANDROID = "http://schemas.android.com/apk/res/android" }
}
