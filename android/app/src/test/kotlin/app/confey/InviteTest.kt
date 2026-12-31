// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey

import android.content.Intent
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class InviteTest {
    private val invite = "confey://pair?k=abc"

    @Test
    fun `a tapped link pairs`() {
        assertEquals(invite, inviteToPair(Intent.ACTION_VIEW, invite, Intent.FLAG_ACTIVITY_NEW_TASK, restored = false))
    }

    @Test
    fun `a recreated activity does not pair again`() {
        assertNull(inviteToPair(Intent.ACTION_VIEW, invite, 0, restored = true))
    }

    @Test
    fun `reopening from Recents does not pair again`() {
        val flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY
        assertNull(inviteToPair(Intent.ACTION_VIEW, invite, flags, restored = false))
    }

    @Test
    fun `a launcher start pairs nothing`() {
        assertNull(inviteToPair(Intent.ACTION_MAIN, null, 0, restored = false))
    }
}
