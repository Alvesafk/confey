// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.pad

/** Where a floating stick currently is, for drawing. */
data class StickDisplay(val centerX: Float, val centerY: Float, val knobX: Float, val knobY: Float)

private const val DPAD_MASK = PadButton.DPAD_UP or PadButton.DPAD_DOWN or
    PadButton.DPAD_LEFT or PadButton.DPAD_RIGHT

/**
 * Turns touches into gamepad state. Each finger keeps the control it first landed on until
 * it lifts, so several fingers can drive several controls at once.
 *
 * Every method returns true when the gamepad state changed and should be sent.
 */
class TouchController(
    private val pad: PadModel,
    private var controls: List<Control>,
    private val onGrab: () -> Unit = {},
) {
    private class Grab(val control: Control, var centerX: Float = 0f, var centerY: Float = 0f) {
        var knobX = 0f
        var knobY = 0f
    }

    private val grabs = mutableMapOf<Long, Grab>()

    fun setControls(newControls: List<Control>) {
        controls = newControls
        cancelAll()
    }

    fun isHeld(control: Control) = grabs.values.any { it.control == control }

    /** Position of the stick under a thumb, or null when that stick is idle. */
    fun stickDisplay(left: Boolean): StickDisplay? =
        grabs.values.firstOrNull { (it.control as? Control.Stick)?.left == left }
            ?.let { StickDisplay(it.centerX, it.centerY, it.knobX, it.knobY) }

    fun isPressed(mask: Int) = pad.isPressed(mask)

    fun pointerDown(id: Long, x: Float, y: Float): Boolean {
        val control = controls.firstOrNull { hit(it, x, y) && !isHeld(it) } ?: return false
        val grab = Grab(control, x, y).also { grabs[id] = it }
        onGrab()
        return apply(grab, x, y)
    }

    fun pointerMove(id: Long, x: Float, y: Float): Boolean {
        val grab = grabs[id] ?: return false
        return apply(grab, x, y)
    }

    fun pointerUp(id: Long): Boolean {
        val grab = grabs.remove(id) ?: return false
        return release(grab)
    }

    /** Lifts every finger, e.g. when the window loses focus. */
    fun cancelAll(): Boolean {
        val before = pad.snapshot()
        grabs.clear()
        pad.releaseAll()
        return pad.snapshot() != before
    }

    private fun hit(control: Control, x: Float, y: Float) = when (control) {
        is Control.Round -> control.area.contains(x, y)
        is Control.Rect -> control.area.contains(x, y)
        is Control.Trigger -> control.area.contains(x, y)
        is Control.DPad -> control.area.contains(x, y)
        is Control.Stick -> control.zone.contains(x, y)
    }

    private fun apply(grab: Grab, x: Float, y: Float): Boolean {
        val before = pad.snapshot()
        when (val control = grab.control) {
            is Control.Round -> pad.setButton(control.mask, true)
            is Control.Rect -> pad.setButton(control.mask, true)
            is Control.Trigger ->
                if (control.left) pad.setLeftTrigger(1f) else pad.setRightTrigger(1f)
            is Control.DPad -> {
                pad.setButton(DPAD_MASK, false)
                pad.setButton(
                    dpadMask(x - control.area.cx, y - control.area.cy, control.area.r),
                    true,
                )
            }
            is Control.Stick -> moveStick(grab, control, x, y)
        }
        return pad.snapshot() != before
    }

    private fun moveStick(grab: Grab, control: Control.Stick, x: Float, y: Float) {
        val radius = control.home.r
        val dx = x - grab.centerX
        val dy = y - grab.centerY
        val vector = stickVector(dx, dy, radius)
        if (control.left) pad.setLeftStick(vector) else pad.setRightStick(vector)
        // The knob follows the thumb but never leaves the base circle.
        val distance = kotlin.math.hypot(dx, dy)
        val scale = if (distance > radius) radius / distance else 1f
        grab.knobX = grab.centerX + dx * scale
        grab.knobY = grab.centerY + dy * scale
    }

    private fun release(grab: Grab): Boolean {
        val before = pad.snapshot()
        when (val control = grab.control) {
            is Control.Round -> pad.setButton(control.mask, false)
            is Control.Rect -> pad.setButton(control.mask, false)
            is Control.Trigger ->
                if (control.left) pad.setLeftTrigger(0f) else pad.setRightTrigger(0f)
            is Control.DPad -> pad.setButton(DPAD_MASK, false)
            is Control.Stick ->
                if (control.left) pad.setLeftStick(StickVector.Neutral)
                else pad.setRightStick(StickVector.Neutral)
        }
        return pad.snapshot() != before
    }
}
