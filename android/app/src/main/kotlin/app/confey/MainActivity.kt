// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.viewModels
import app.confey.ui.ConfeyApp

class MainActivity : ComponentActivity() {
    private val model: AppViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent { ConfeyApp(model) }
        handle(intent, restored = savedInstanceState != null)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent, restored = false)
    }

    private fun handle(intent: Intent, restored: Boolean) {
        inviteToPair(intent.action, intent.dataString, intent.flags, restored)?.let(model::pairWith)
    }
}

/**
 * The pairing link a launch asks for. A recreated activity and a relaunch from Recents hand
 * over an intent that was already used, and an invite only works once.
 */
internal fun inviteToPair(action: String?, data: String?, flags: Int, restored: Boolean): String? =
    data.takeIf {
        action == Intent.ACTION_VIEW && !restored && flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0
    }
