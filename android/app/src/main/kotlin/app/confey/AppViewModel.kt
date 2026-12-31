// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey

import android.app.Application
import android.net.Uri
import android.net.wifi.WifiManager
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.confey_ffi.Confey
import uniffi.confey_ffi.DiscoveredPc
import uniffi.confey_ffi.GamepadState
import uniffi.confey_ffi.LinkState
import uniffi.confey_ffi.PadConnection
import uniffi.confey_ffi.SavedPc

sealed interface Screen {
    data object Home : Screen
    data object Scan : Screen
    data class Playing(val name: String) : Screen
}

data class UiState(
    val screen: Screen = Screen.Home,
    val saved: List<SavedPc> = emptyList(),
    val nearby: List<DiscoveredPc> = emptyList(),
    val busy: Boolean = false,
    val message: String? = null,
)

/** True when this discovered PC is the saved one; an empty fingerprint matches nothing. */
fun DiscoveredPc.matches(pc: SavedPc) = fingerprint.isNotEmpty() && pc.keyHex.startsWith(fingerprint)

private const val DISCOVERY_MS = 2500u
private const val INVITE_PREFIX = "confey://pair?"

class AppViewModel(app: Application) : AndroidViewModel(app) {
    private val _ui = MutableStateFlow(UiState())
    val ui = _ui.asStateFlow()

    private var confey: Confey? = null
    private var connection: PadConnection? = null
    private var session: Job? = null

    // Only the latest state matters, and sockets must not be touched from the UI thread.
    private val outbox = Channel<GamepadState>(Channel.CONFLATED)

    init {
        refresh()
    }

    fun refresh() = launchBusy {
        val client = client()
        _ui.update { it.copy(saved = client.savedPcs()) }
        val nearby = withMulticastLock { client.discover(DISCOVERY_MS) }
        _ui.update { it.copy(nearby = nearby) }
    }

    fun startScan() = _ui.update { it.copy(screen = Screen.Scan, message = null) }

    fun cancelScan() = _ui.update { it.copy(screen = Screen.Home) }

    /** Handles a scanned QR code or a tapped `confey://pair` link. */
    fun pairWith(invite: String) {
        if (!invite.startsWith(INVITE_PREFIX)) {
            _ui.update { it.copy(screen = Screen.Home, message = "That is not a confey pairing code.") }
            return
        }
        launchBusy {
            val name = Uri.parse(invite).host ?: "PC"
            val opened = client().pair(invite, "PC")
            _ui.update { it.copy(saved = client().savedPcs()) }
            play(opened, name)
        }
    }

    fun connectTo(pc: SavedPc) = launchBusy {
        val client = client()
        val nearby = _ui.value.nearby.filter { it.matches(pc) }
        val addrs = (listOfNotNull(pc.lastAddr) + nearby.flatMap { it.addrs }).distinct()
        play(client.connect(pc.keyHex, addrs), pc.name)
    }

    fun forget(pc: SavedPc) = launchBusy {
        client().forget(pc.keyHex)
        _ui.update { it.copy(saved = client().savedPcs()) }
    }

    fun send(state: GamepadState) {
        outbox.trySend(state)
    }

    fun disconnect(message: String? = null) {
        session?.cancel()
        session = null
        connection?.let {
            it.disconnect()
            it.close()
        }
        connection = null
        _ui.update { it.copy(screen = Screen.Home, message = message) }
        refresh()
    }

    private fun play(opened: PadConnection, name: String) {
        connection = opened
        _ui.update { it.copy(screen = Screen.Playing(name), message = null) }
        session = viewModelScope.launch(Dispatchers.IO) {
            launch {
                for (state in outbox) {
                    try {
                        opened.setState(state)
                    } catch (_: Exception) {
                        // A dead link is detected by the linkState watchdog below.
                    }
                }
            }
            while (opened.linkState() != LinkState.LOST) delay(500)
            withContext(Dispatchers.Main) { disconnect("Connection to the PC was lost.") }
        }
    }

    private suspend fun client(): Confey = withContext(Dispatchers.IO) {
        confey ?: Confey(getApplication<Application>().filesDir.path).also { confey = it }
    }

    private fun launchBusy(block: suspend () -> Unit) {
        viewModelScope.launch(Dispatchers.IO) {
            _ui.update { it.copy(busy = true, message = null) }
            try {
                block()
            } catch (e: Exception) {
                _ui.update { it.copy(screen = Screen.Home, message = e.message ?: "Something went wrong.") }
            } finally {
                _ui.update { it.copy(busy = false) }
            }
        }
    }

    /** Android drops multicast packets unless an app holds this lock, and mDNS needs them. */
    private fun <T> withMulticastLock(block: () -> T): T {
        val wifi = getApplication<Application>().getSystemService(WifiManager::class.java)
        val lock = wifi.createMulticastLock("confey").apply {
            setReferenceCounted(false)
            acquire()
        }
        try {
            return block()
        } finally {
            lock.release()
        }
    }

    override fun onCleared() {
        connection?.let {
            it.disconnect()
            it.close()
        }
        confey?.close()
    }
}
