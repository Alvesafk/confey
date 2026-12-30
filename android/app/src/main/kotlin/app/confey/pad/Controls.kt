// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.pad

import kotlin.math.atan2
import kotlin.math.hypot

data class Circle(val cx: Float, val cy: Float, val r: Float) {
    fun contains(x: Float, y: Float) = hypot(x - cx, y - cy) <= r
}

data class Box(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    fun contains(x: Float, y: Float) = x in left..right && y in top..bottom
}

/** One touchable element of the on-screen gamepad, already placed in screen pixels. */
sealed interface Control {
    /** Round button such as A, B, X, Y. */
    data class Round(val label: String, val mask: Int, val area: Circle) : Control

    /** Rectangular button such as LB, RB, Start, Back. */
    data class Rect(val label: String, val mask: Int, val area: Box) : Control

    /** Analog trigger, pressed all the way while touched. */
    data class Trigger(val label: String, val left: Boolean, val area: Box) : Control

    data class DPad(val area: Circle) : Control

    /**
     * A stick that appears wherever the thumb lands inside [zone]. [home] is where it is
     * drawn while idle and gives the travel radius.
     */
    data class Stick(val left: Boolean, val zone: Box, val home: Circle) : Control
}

/** The standard Xbox-style arrangement for a landscape screen of the given size in pixels. */
fun defaultLayout(width: Float, height: Float): List<Control> {
    val h = height
    fun circle(fx: Float, fy: Float, r: Float) = Circle(fx * width, fy * height, r * h)
    fun box(fx: Float, fy: Float, fw: Float, fh: Float) =
        Box(fx * width, fy * height, (fx + fw) * width, (fy + fh) * height)

    val faceCenterX = 0.86f
    val faceCenterY = 0.52f
    val faceOffset = 0.17f * h / width
    val faceR = 0.105f
    return listOf(
        Control.DPad(circle(0.42f, 0.72f, 0.2f)),
        Control.Round("Y", PadButton.Y, circle(faceCenterX, faceCenterY - 0.17f, faceR)),
        Control.Round("A", PadButton.A, circle(faceCenterX, faceCenterY + 0.17f, faceR)),
        Control.Round("X", PadButton.X, circle(faceCenterX - faceOffset, faceCenterY, faceR)),
        Control.Round("B", PadButton.B, circle(faceCenterX + faceOffset, faceCenterY, faceR)),
        Control.Trigger("LT", true, box(0.02f, 0.03f, 0.13f, 0.2f)),
        Control.Rect("LB", PadButton.LEFT_SHOULDER, box(0.15f, 0.03f, 0.13f, 0.2f)),
        Control.Trigger("RT", false, box(0.85f, 0.03f, 0.13f, 0.2f)),
        Control.Rect("RB", PadButton.RIGHT_SHOULDER, box(0.72f, 0.03f, 0.13f, 0.2f)),
        Control.Rect("Back", PadButton.BACK, box(0.4f, 0.04f, 0.09f, 0.12f)),
        Control.Rect("Start", PadButton.START, box(0.51f, 0.04f, 0.09f, 0.12f)),
        // Stick zones are large and generic, so they come last: a specific control wins an overlap.
        Control.Stick(true, box(0f, 0.28f, 0.36f, 0.72f), circle(0.16f, 0.64f, 0.19f)),
        Control.Stick(false, box(0.56f, 0.55f, 0.20f, 0.45f), circle(0.66f, 0.74f, 0.16f)),
    )
}

/** Which D-pad directions a touch at the given offset from the pad centre selects. */
fun dpadMask(dx: Float, dy: Float, radius: Float, deadZone: Float = 0.25f): Int {
    val distance = hypot(dx, dy)
    if (distance < radius * deadZone) return 0
    // 0 degrees is right, 90 is down because screen y grows downwards.
    val degrees = Math.toDegrees(atan2(dy, dx).toDouble())
    var mask = 0
    if (degrees > -157.5 && degrees < -22.5) mask = mask or PadButton.DPAD_UP
    if (degrees > 22.5 && degrees < 157.5) mask = mask or PadButton.DPAD_DOWN
    if (degrees > 112.5 || degrees < -112.5) mask = mask or PadButton.DPAD_LEFT
    if (degrees > -67.5 && degrees < 67.5) mask = mask or PadButton.DPAD_RIGHT
    return mask
}
