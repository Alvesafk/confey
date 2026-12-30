// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.pad

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class TouchControllerTest {
    private val width = 2400f
    private val height = 1080f
    private val pad = PadModel()
    private var grabs = 0
    private val controller = TouchController(pad, defaultLayout(width, height)) { grabs++ }

    private fun round(label: String) =
        defaultLayout(width, height).filterIsInstance<Control.Round>().first { it.label == label }

    private fun stick(left: Boolean) =
        defaultLayout(width, height).filterIsInstance<Control.Stick>().first { it.left == left }

    private fun buttons() = pad.snapshot().buttons.toInt()

    @Test
    fun `touching a button presses it and lifting releases it`() {
        val a = round("A").area
        assertTrue(controller.pointerDown(1, a.cx, a.cy))
        assertEquals(PadButton.A, buttons())
        assertTrue(controller.pointerUp(1))
        assertEquals(0, buttons())
    }

    @Test
    fun `touching empty space does nothing`() {
        assertFalse(controller.pointerDown(1, width * 0.5f, height * 0.5f))
        assertFalse(controller.pointerUp(1))
        assertEquals(0, grabs)
    }

    @Test
    fun `a stick and a button can be held at the same time`() {
        val zone = stick(true)
        controller.pointerDown(1, zone.home.cx, zone.home.cy)
        controller.pointerMove(1, zone.home.cx + zone.home.r, zone.home.cy)
        val b = round("B").area
        controller.pointerDown(2, b.cx, b.cy)

        val state = pad.snapshot()
        assertEquals(32767.toShort(), state.leftStickX)
        assertEquals(PadButton.B, state.buttons.toInt())

        controller.pointerUp(2)
        assertEquals(32767.toShort(), pad.snapshot().leftStickX, "releasing B keeps the stick held")
    }

    @Test
    fun `the stick centres where the thumb first lands`() {
        val zone = stick(true)
        val x = zone.zone.left + 40f
        val y = zone.zone.top + 40f
        controller.pointerDown(1, x, y)
        assertEquals(0.toShort(), pad.snapshot().leftStickX, "landing alone does not move the stick")
        controller.pointerMove(1, x, y - zone.home.r)
        assertEquals(32767.toShort(), pad.snapshot().leftStickY, "pushing up is positive")
        assertEquals(StickDisplay(x, y, x, y - zone.home.r), controller.stickDisplay(true))
    }

    @Test
    fun `the stick knob stays inside its base while the output saturates`() {
        val zone = stick(false)
        val x = zone.home.cx
        val y = zone.home.cy
        controller.pointerDown(1, x, y)
        controller.pointerMove(1, x + zone.home.r * 3, y)
        assertEquals(32767.toShort(), pad.snapshot().rightStickX)
        assertEquals(x + zone.home.r, controller.stickDisplay(false)!!.knobX)
    }

    @Test
    fun `lifting the thumb recentres the stick`() {
        val zone = stick(true)
        controller.pointerDown(1, zone.home.cx, zone.home.cy)
        controller.pointerMove(1, zone.home.cx + zone.home.r, zone.home.cy)
        assertTrue(controller.pointerUp(1))
        assertEquals(0.toShort(), pad.snapshot().leftStickX)
        assertNull(controller.stickDisplay(true))
    }

    @Test
    fun `moving inside the dead zone reports no change`() {
        val zone = stick(true)
        controller.pointerDown(1, zone.home.cx, zone.home.cy)
        assertFalse(controller.pointerMove(1, zone.home.cx + 2f, zone.home.cy))
    }

    @Test
    fun `sliding on the d-pad changes direction and diagonals press two`() {
        val dpad = defaultLayout(width, height).filterIsInstance<Control.DPad>().single().area
        controller.pointerDown(1, dpad.cx, dpad.cy - dpad.r * 0.8f)
        assertEquals(PadButton.DPAD_UP, buttons())
        controller.pointerMove(1, dpad.cx - dpad.r * 0.6f, dpad.cy - dpad.r * 0.6f)
        assertEquals(PadButton.DPAD_UP or PadButton.DPAD_LEFT, buttons())
        controller.pointerMove(1, dpad.cx + dpad.r * 0.8f, dpad.cy)
        assertEquals(PadButton.DPAD_RIGHT, buttons())
        controller.pointerUp(1)
        assertEquals(0, buttons())
    }

    @Test
    fun `the d-pad centre is a dead spot`() {
        val dpad = defaultLayout(width, height).filterIsInstance<Control.DPad>().single().area
        assertFalse(controller.pointerDown(1, dpad.cx, dpad.cy))
    }

    @Test
    fun `triggers press fully and shoulders are plain buttons`() {
        val layout = defaultLayout(width, height)
        val lt = layout.filterIsInstance<Control.Trigger>().first { it.left }.area
        val rb = layout.filterIsInstance<Control.Rect>().first { it.label == "RB" }.area
        controller.pointerDown(1, (lt.left + lt.right) / 2, (lt.top + lt.bottom) / 2)
        controller.pointerDown(2, (rb.left + rb.right) / 2, (rb.top + rb.bottom) / 2)
        val state = pad.snapshot()
        assertEquals(255.toUByte(), state.leftTrigger)
        assertEquals(PadButton.RIGHT_SHOULDER, state.buttons.toInt())
    }

    @Test
    fun `a second finger cannot grab a control that is already held`() {
        val a = round("A").area
        assertTrue(controller.pointerDown(1, a.cx, a.cy))
        assertFalse(controller.pointerDown(2, a.cx, a.cy))
        controller.pointerUp(2)
        assertEquals(PadButton.A, buttons(), "the extra finger lifting must not release A")
    }

    @Test
    fun `haptic feedback fires once per grabbed control`() {
        val a = round("A").area
        controller.pointerDown(1, a.cx, a.cy)
        controller.pointerMove(1, a.cx + 3f, a.cy)
        assertEquals(1, grabs)
    }

    @Test
    fun `cancelling releases everything`() {
        val a = round("A").area
        controller.pointerDown(1, a.cx, a.cy)
        assertTrue(controller.cancelAll())
        assertEquals(0, buttons())
        assertFalse(controller.cancelAll())
    }

    @Test
    fun `the centre of every control grabs that control on common screens`() {
        val screens = listOf(
            2400f to 1080f, 1920f to 1080f, 1280f to 720f, 2560f to 1600f, 2000f to 1200f,
            2796f to 1290f, 1600f to 720f,
        )
        for ((w, h) in screens) {
            for (control in defaultLayout(w, h)) {
                val (x, y) = centre(control)
                val fresh = TouchController(PadModel(), defaultLayout(w, h))
                fresh.pointerDown(1, x, y)
                assertTrue(fresh.isHeld(control), "$control is shadowed on ${w}x$h")
            }
        }
    }

    @Test
    fun `no two non-zone controls overlap on common screens`() {
        for ((w, h) in listOf(2400f to 1080f, 1280f to 720f, 2560f to 1600f)) {
            val fixed = defaultLayout(w, h).filter { it !is Control.Stick }
            for (control in fixed) {
                val (x, y) = centre(control)
                val owners = fixed.filter { other ->
                    when (other) {
                        is Control.Round -> other.area.contains(x, y)
                        is Control.Rect -> other.area.contains(x, y)
                        is Control.Trigger -> other.area.contains(x, y)
                        is Control.DPad -> other.area.contains(x, y)
                        is Control.Stick -> false
                    }
                }
                assertEquals(listOf(control), owners, "$control overlaps another control on ${w}x$h")
            }
        }
    }

    private fun centre(control: Control): Pair<Float, Float> = when (control) {
        is Control.Round -> control.area.cx to control.area.cy
        is Control.Rect -> (control.area.left + control.area.right) / 2 to
            (control.area.top + control.area.bottom) / 2
        is Control.Trigger -> (control.area.left + control.area.right) / 2 to
            (control.area.top + control.area.bottom) / 2
        is Control.DPad -> control.area.cx to control.area.cy - control.area.r * 0.8f
        is Control.Stick -> control.home.cx to control.home.cy
    }
}
