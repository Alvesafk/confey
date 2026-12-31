// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import uniffi.confey_ffi.LinkState

class PlayingTest {
    private val playing = Screen.Playing("PC")

    @Test
    fun `reconnecting shows the banner and keeps playing`() {
        assertEquals(Screen.Playing("PC", reconnecting = true), playing.after(LinkState.RECONNECTING))
    }

    @Test
    fun `connecting again hides the banner`() {
        val reconnecting = playing.copy(reconnecting = true)
        assertEquals(playing, reconnecting.after(LinkState.CONNECTED))
    }

    @Test
    fun `a lost link ends the game`() {
        assertNull(playing.after(LinkState.LOST))
        assertNull(playing.copy(reconnecting = true).after(LinkState.LOST))
    }

    @Test
    fun aPairingLinkIsIgnoredOnlyWhilePlaying() {
        assertTrue(Screen.Home.acceptsInvite)
        assertTrue(Screen.Scan.acceptsInvite)
        assertFalse(Screen.Playing("PC").acceptsInvite)
        assertFalse(Screen.Playing("PC", reconnecting = true).acceptsInvite)
    }
}
