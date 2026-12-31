// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import app.confey.AppViewModel
import app.confey.Screen

@Composable
fun ConfeyApp(model: AppViewModel) {
    val state by model.ui.collectAsState()
    MaterialTheme(colorScheme = darkColorScheme()) {
        Surface {
            when (val screen = state.screen) {
                Screen.Home -> HomeScreen(
                    state = state,
                    onConnect = model::connectTo,
                    onForget = model::forget,
                    onPair = model::startScan,
                    onRefresh = model::refresh,
                )
                Screen.Scan -> ScanScreen(onCode = model::pairWith, onCancel = model::cancelScan)
                is Screen.Playing -> ControllerScreen(
                    reconnecting = screen.reconnecting,
                    onState = model::send,
                    onExit = { model.disconnect() },
                )
            }
        }
    }
}
