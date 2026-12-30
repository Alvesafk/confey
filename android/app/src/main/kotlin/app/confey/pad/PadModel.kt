// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.pad

import kotlin.math.hypot
import kotlin.math.roundToInt
import uniffi.confey_ffi.GamepadState

/** Xbox 360 button bits, identical to the layout the Rust side and the PC driver use. */
object PadButton {
    const val DPAD_UP = 0x0001
    const val DPAD_DOWN = 0x0002
    const val DPAD_LEFT = 0x0004
    const val DPAD_RIGHT = 0x0008
    const val START = 0x0010
    const val BACK = 0x0020
    const val LEFT_THUMB = 0x0040
    const val RIGHT_THUMB = 0x0080
    const val LEFT_SHOULDER = 0x0100
    const val RIGHT_SHOULDER = 0x0200
    const val GUIDE = 0x0400
    const val A = 0x1000
    const val B = 0x2000
    const val X = 0x4000
    const val Y = 0x8000
}

/** A stick position in -1..1 on each axis, with up and right positive. */
data class StickVector(val x: Float, val y: Float) {
    companion object {
        val Neutral = StickVector(0f, 0f)
    }
}

/**
 * Converts a finger offset from the stick centre (screen pixels, y growing downwards)
 * into a stick vector. The result is clamped to the unit circle and the dead zone is
 * removed so the output still reaches 1 at full travel.
 */
fun stickVector(dx: Float, dy: Float, radius: Float, deadZone: Float = 0.1f): StickVector {
    val distance = hypot(dx, dy)
    if (radius <= 0f || distance == 0f) return StickVector.Neutral
    val travel = (distance / radius).coerceAtMost(1f)
    if (travel <= deadZone) return StickVector.Neutral
    val scaled = (travel - deadZone) / (1f - deadZone)
    return StickVector(x = dx / distance * scaled, y = -dy / distance * scaled)
}

/** Everything the player is holding right now. Not thread-safe: use from the UI thread. */
class PadModel {
    private var buttons = 0
    private var leftTrigger = 0f
    private var rightTrigger = 0f
    private var leftStick = StickVector.Neutral
    private var rightStick = StickVector.Neutral

    fun setButton(mask: Int, pressed: Boolean) {
        buttons = if (pressed) buttons or mask else buttons and mask.inv()
    }

    fun isPressed(mask: Int) = buttons and mask == mask

    fun setLeftTrigger(amount: Float) {
        leftTrigger = amount.coerceIn(0f, 1f)
    }

    fun setRightTrigger(amount: Float) {
        rightTrigger = amount.coerceIn(0f, 1f)
    }

    fun setLeftStick(stick: StickVector) {
        leftStick = stick
    }

    fun setRightStick(stick: StickVector) {
        rightStick = stick
    }

    fun releaseAll() {
        buttons = 0
        leftTrigger = 0f
        rightTrigger = 0f
        leftStick = StickVector.Neutral
        rightStick = StickVector.Neutral
    }

    fun snapshot() = GamepadState(
        buttons = buttons.toUShort(),
        leftTrigger = (leftTrigger * 255f).roundToInt().toUByte(),
        rightTrigger = (rightTrigger * 255f).roundToInt().toUByte(),
        leftStickX = axis(leftStick.x),
        leftStickY = axis(leftStick.y),
        rightStickX = axis(rightStick.x),
        rightStickY = axis(rightStick.y),
    )

    private fun axis(value: Float): Short = (value.coerceIn(-1f, 1f) * 32767f).roundToInt().toShort()
}
