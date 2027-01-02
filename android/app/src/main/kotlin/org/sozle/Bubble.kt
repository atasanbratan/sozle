package org.sozle

import android.accessibilityservice.AccessibilityService
import android.animation.ValueAnimator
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
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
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
import android.view.animation.PathInterpolator
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.hypot

private const val HOLD_MS = 250L
private const val MESSAGE_MS = 2500L
private const val FADE_MS = 1500L
private const val SNOOZE_MS = 10 * 60_000L
private const val STRONG = 2 * SensorManager.GRAVITY_EARTH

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
    /** Where the bubble is dropped to snooze: a moon, and what it does. */
    private lateinit var dock: View
    private lateinit var moon: ImageView
    private lateinit var dockText: TextView
    private val sensors by lazy { getSystemService(SensorManager::class.java) }
    private val place = overlay(0)

    private fun overlay(flags: Int) = WindowManager.LayoutParams(
        WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS or flags,
        PixelFormat.TRANSLUCENT,
    )

    private var shown = false
    private var holding = false
    /** Under the finger, or on its way to a side or to snooze. */
    private var moving = false
    private var gliding: ValueAnimator? = null
    private var keyboardHeight = 0
    /** How far above the keyboard: room for a chat's message box, or where the user dragged it. */
    private var lift = 0
    /** The field the words were spoken for. */
    private var target: AccessibilityNodeInfo? = null
    private val hideLabel = Runnable { label.visibility = View.GONE; fade(out = true); update() }
    private val hideDock = Runnable { dock.animate().alpha(0f).setDuration(150).withEndAction { dock.visibility = View.GONE } }

    override fun onServiceConnected() {
        wm = getSystemService(WindowManager::class.java)
        lift = prefs(this).getInt("bubble_lift", dp(72))
        dock = View.inflate(ContextThemeWrapper(this, R.style.App), R.layout.dock, null)
        moon = dock.findViewById(R.id.moon)
        dockText = dock.findViewById(R.id.dock_text)
        dock.visibility = View.GONE
        // always there, though hidden: of two windows the later one is on top, and that has to be the bubble
        wm.addView(dock, overlay(WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE).apply { gravity = Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL; y = dp(48) })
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
        side(prefs(this).getBoolean("bubble_left", false))
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent) = update()
    override fun onInterrupt() {}

    override fun onDestroy() {
        if (::root.isInitialized) {
            dictation.cancel()
            gliding?.cancel()
            root.removeCallbacks(hideLabel)
            if (shown) wm.removeView(root)
            wm.removeView(dock)
            sensors.unregisterListener(shake)
        }
        super.onDestroy()
    }

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    private fun focusedField() = findFocus(AccessibilityNodeInfo.FOCUS_INPUT)?.takeIf { it.isEditable && !it.isPassword }

    /** Above the keyboard, and never above the screen, which may have been turned since. */
    private fun restingY() = keyboardHeight + lift.coerceIn(0, (screen().y - keyboardHeight - dp(120)).coerceAtLeast(0))

    /** Shown while the keyboard is open on a text field, and until a dictation or message is over. */
    private fun update() {
        if (!::root.isInitialized) return
        val keyboard = windows.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }
        if (keyboard != null) {
            val height = screen().y
            keyboardHeight = (height - Rect().also(keyboard::getBoundsInScreen).top).coerceIn(0, height * 2 / 3)
        }
        val awake = SystemClock.elapsedRealtime() >= snoozedUntil
        if (awake) sensors.unregisterListener(shake)
        val show = moving || dictation.busy || label.visibility == View.VISIBLE || awake && keyboard != null && focusedField() != null
        val y = restingY()
        if (show && !shown) {
            // this service outlives a change of the language
            if (root.context.getString(R.string.code) != speaking(this).getString(R.string.code)) build()
            place.x = 0
            place.y = y
            go.isEnabled = true
            go.scaleX = 1f
            go.scaleY = 1f
            wm.addView(root, place)
            root.alpha = 1f
            fade(out = true)
            dictation.warmUp()
        } else if (!show && shown) {
            wm.removeView(root)
        } else if (show && !moving && place.y != y) move(0, y)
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
        fade(out = false)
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
        if (message != null) root.postDelayed(hideLabel, MESSAGE_MS) else fade(out = true)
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

    /** Full while it is used; afterwards half see-through, so that it hides little of the app. */
    private fun fade(out: Boolean) {
        root.animate().alpha(if (out) .5f else 1f).setStartDelay(if (out) FADE_MS else 0).setDuration(200)
    }

    /** The side it stands at. Its buttons open towards the middle, so that the bubble stays under the finger. */
    private fun side(left: Boolean) {
        val side = if (left) Gravity.LEFT else Gravity.RIGHT
        place.gravity = Gravity.BOTTOM or side
        (root as LinearLayout).gravity = side
        val row = cancel.parent as LinearLayout
        row.removeView(cancel)
        row.removeView(wave)
        row.addView(wave, if (left) 1 else 0)
        row.addView(cancel, if (left) 2 else 0)
    }

    private val onLeft get() = place.gravity and Gravity.LEFT == Gravity.LEFT

    private fun screen() = Point().also { @Suppress("DEPRECATION") wm.defaultDisplay.getRealSize(it) }

    /** The middle of a view on the screen. */
    private fun middle(v: View): Point {
        val at = IntArray(2).also(v::getLocationOnScreen)
        return Point(at[0] + (v.width * v.scaleX / 2).toInt(), at[1] + (v.height * v.scaleY / 2).toInt())
    }

    private fun overMoon() = middle(go).let { b -> middle(moon).let { m -> hypot((b.x - m.x).toFloat(), (b.y - m.y).toFloat()) } } < dp(64)

    private fun move(x: Int, y: Int) {
        place.x = x
        place.y = y
        wm.updateViewLayout(root, place)
    }

    private fun glide(x: Int, y: Int, step: (Float) -> Unit = {}, end: () -> Unit) {
        val (fromX, fromY) = place.x to place.y
        gliding = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 300
            interpolator = PathInterpolator(.2f, .8f, .2f, 1f)
            addUpdateListener {
                val t = it.animatedFraction
                step(t)
                move(fromX + ((x - fromX) * t).toInt(), fromY + ((y - fromY) * t).toInt())
                if (t == 1f) { // not reached when a finger catches it on its way
                    moving = false
                    end()
                    update()
                }
            }
            start()
        }
    }

    private fun showDock(text: Int, icon: Int = R.drawable.moon) {
        dock.removeCallbacks(hideDock)
        dockText.text = root.context.getString(text)
        moon.setImageResource(icon)
        dock.animate().cancel()
        if (dock.visibility != View.VISIBLE) dock.alpha = 0f
        dock.visibility = View.VISIBLE
        dock.animate().alpha(1f).setDuration(150).withEndAction(null)
        big(false)
    }

    private fun big(on: Boolean) { moon.animate().scaleX(if (on) 1.25f else 1f).scaleY(if (on) 1.25f else 1f).setDuration(150) }

    /** The finger let go: to snooze over the moon, otherwise to the nearer side. */
    private fun drop() {
        if (overMoon()) return snooze()
        hideDock.run()
        val left = middle(go).x < screen().x / 2
        if (left != onLeft) {
            place.x = screen().x - root.width - place.x // the same spot, seen from the other side
            side(left)
        }
        // dropped on the keyboard it goes back above it
        lift = (place.y - keyboardHeight).coerceAtLeast(0)
        prefs(this).edit().putInt("bubble_lift", lift).putBoolean("bubble_left", left).apply()
        glide(0, restingY()) { fade(out = true) }
    }

    /** Three strong moves, each soon after the last: a phone that is dropped or put down makes only one or two. */
    private val shake = object : SensorEventListener {
        private var moves = 0
        private var last = 0L

        override fun onSensorChanged(e: SensorEvent) {
            val (x, y, z) = e.values
            val now = e.timestamp / 1_000_000
            val since = now - last
            if (x * x + y * y + z * z < STRONG * STRONG || since < 120) return
            moves = if (since < 600) moves + 1 else 1
            last = now
            if (moves < 3) return
            moves = 0
            snoozedUntil = 0
            buzz(dock)
            update()
            if (!shown) tell(R.string.bubble_back, R.drawable.face) // no keyboard is open to show it
        }

        override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) {}
    }

    /** A message where the moon was. */
    private fun tell(text: Int, icon: Int) {
        showDock(text, icon)
        dock.postDelayed(hideDock, 2 * MESSAGE_MS) // two lines to read
    }

    private fun snooze() {
        val (b, m) = middle(go) to middle(moon)
        go.isEnabled = false // nothing catches it any more
        buzz(root)
        glide(place.x + (m.x - b.x) * if (onLeft) 1 else -1, place.y + b.y - m.y, { go.scaleX = 1 - it; go.scaleY = 1 - it }) {
            snoozedUntil = SystemClock.elapsedRealtime() + SNOOZE_MS
            dock.postDelayed(::update, SNOOZE_MS)
            sensors.registerListener(shake, sensors.getDefaultSensor(Sensor.TYPE_ACCELEROMETER), SensorManager.SENSOR_DELAY_GAME)
            tell(R.string.snoozed, R.drawable.moon)
        }
    }

    /** Tap: start, and tap again to finish. Hold: speak until released. Drag: to either side, up or down, or to snooze. */
    private inner class Touch : View.OnTouchListener {
        private var downX = 0f
        private var downY = 0f
        private var from = Point()
        private var dragging = false
        private var over = false
        private val hold = Runnable {
            holding = true
            start()
            if (!dictation.busy) holding = false
        }

        @SuppressLint("ClickableViewAccessibility") // a tap is performClick
        override fun onTouch(v: View, e: MotionEvent): Boolean {
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    gliding?.cancel()
                    fade(out = false)
                    downX = e.rawX
                    downY = e.rawY
                    from = Point(place.x, place.y)
                    dragging = false
                    if (!dictation.busy && !moving) v.postDelayed(hold, HOLD_MS)
                }
                MotionEvent.ACTION_MOVE -> {
                    val (dx, dy) = e.rawX - downX to e.rawY - downY
                    if (!dictation.busy && (dragging || hypot(dx, dy) > ViewConfiguration.get(v.context).scaledTouchSlop)) {
                        v.removeCallbacks(hold)
                        if (!dragging) {
                            dragging = true
                            moving = true
                            over = false
                            root.removeCallbacks(hideLabel)
                            label.visibility = View.GONE
                            showDock(R.string.snooze_here)
                        }
                        val room = screen()
                        move(
                            (from.x + if (onLeft) dx else -dx).toInt().coerceIn(0, room.x - v.width),
                            (from.y - dy).toInt().coerceIn(0, room.y - 2 * v.height),
                        )
                        if (over != overMoon()) {
                            over = !over
                            big(over)
                            if (over) buzz(v)
                        }
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    v.removeCallbacks(hold)
                    if (holding) {
                        holding = false
                        dictation.stop()
                    } else if (moving) drop()
                    else {
                        if (!dictation.busy) fade(out = true)
                        if (e.actionMasked == MotionEvent.ACTION_UP) v.performClick()
                    }
                }
            }
            return true
        }
    }

    companion object {
        /** In [SystemClock.elapsedRealtime]. Shaking the phone ends it, or opening the app. */
        var snoozedUntil = 0L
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
