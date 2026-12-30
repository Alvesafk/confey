// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.pad

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class PadModelTest {
    @Test
    fun `pushing a stick up gives a positive y`() {
        val up = stickVector(dx = 0f, dy = -100f, radius = 100f)
        assertTrue(up.x == 0f)
        assertEquals(1f, up.y)
    }

    @Test
    fun `pushing a stick right gives a positive x`() {
        val right = stickVector(dx = 100f, dy = 0f, radius = 100f)
        assertEquals(1f, right.x)
        assertTrue(right.y == 0f)
    }

    @Test
    fun `travel beyond the radius is clamped to full deflection`() {
        val far = stickVector(dx = 900f, dy = 0f, radius = 100f)
        assertEquals(1f, far.x)
    }

    @Test
    fun `the dead zone swallows tiny movements`() {
        assertEquals(StickVector.Neutral, stickVector(5f, 5f, radius = 100f, deadZone = 0.1f))
    }

    @Test
    fun `output grows smoothly from zero at the dead zone edge`() {
        val justOut = stickVector(11f, 0f, radius = 100f, deadZone = 0.1f)
        assertTrue(justOut.x in 0f..0.02f, "was ${justOut.x}")
    }

    @Test
    fun `diagonal travel never exceeds the unit circle`() {
        val v = stickVector(100f, -100f, radius = 100f)
        assertTrue(v.x * v.x + v.y * v.y <= 1.0001f)
    }

    @Test
    fun `zero radius or no movement is neutral`() {
        assertEquals(StickVector.Neutral, stickVector(10f, 10f, radius = 0f))
        assertEquals(StickVector.Neutral, stickVector(0f, 0f, radius = 100f))
    }

    @Test
    fun `buttons combine and release independently`() {
        val pad = PadModel()
        pad.setButton(PadButton.A, true)
        pad.setButton(PadButton.DPAD_UP, true)
        assertEquals((PadButton.A or PadButton.DPAD_UP).toUShort(), pad.snapshot().buttons)
        pad.setButton(PadButton.A, false)
        assertEquals(PadButton.DPAD_UP.toUShort(), pad.snapshot().buttons)
    }

    @Test
    fun `the top button bit survives the unsigned conversion`() {
        val pad = PadModel()
        pad.setButton(PadButton.Y, true)
        assertEquals(0x8000.toUShort(), pad.snapshot().buttons)
    }

    @Test
    fun `triggers map to the full byte range`() {
        val pad = PadModel()
        pad.setLeftTrigger(1f)
        pad.setRightTrigger(0.5f)
        pad.setLeftTrigger(2f)
        val state = pad.snapshot()
        assertEquals(255.toUByte(), state.leftTrigger)
        assertEquals(128.toUByte(), state.rightTrigger)
    }

    @Test
    fun `sticks map to the signed 16 bit range`() {
        val pad = PadModel()
        pad.setLeftStick(StickVector(1f, -1f))
        pad.setRightStick(StickVector(-0.5f, 0f))
        val state = pad.snapshot()
        assertEquals(32767.toShort(), state.leftStickX)
        assertEquals((-32767).toShort(), state.leftStickY)
        assertEquals((-16383).toShort(), state.rightStickX)
    }

    @Test
    fun `releaseAll returns every control to neutral`() {
        val pad = PadModel()
        pad.setButton(PadButton.B, true)
        pad.setLeftTrigger(1f)
        pad.setLeftStick(StickVector(1f, 1f))
        pad.releaseAll()
        val state = pad.snapshot()
        assertEquals(0.toUShort(), state.buttons)
        assertEquals(0.toUByte(), state.leftTrigger)
        assertEquals(0.toShort(), state.leftStickX)
    }
}
