// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey

import android.app.Application
import android.net.ConnectivityManager
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Process
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.util.concurrent.Executors
import kotlin.concurrent.thread
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.asCoroutineDispatcher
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
    data class Playing(val name: String, val reconnecting: Boolean = false) : Screen
}

/** The playing screen once the link reports [link]; null when the link is lost for good. */
fun Screen.Playing.after(link: LinkState): Screen.Playing? = when (link) {
    LinkState.CONNECTED -> copy(reconnecting = false)
    LinkState.RECONNECTING -> copy(reconnecting = true)
    LinkState.LOST -> null
}

/** A pairing link must not interrupt a running game. */
val Screen.acceptsInvite get() = this !is Screen.Playing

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
private const val LINK_POLL_MS = 250L

/** Everything a running game holds, released together when it ends. */
private class PlaySession(
    private val connection: PadConnection,
    private val job: Job,
    private val resources: List<AutoCloseable>,
) {
    fun end() {
        job.cancel()
        resources.forEach { it.close() }
        // Closing waits for a reconnect attempt in flight, which can take seconds, so keep it off the main thread.
        thread(name = "confey-close") {
            connection.disconnect()
            connection.close()
        }
    }
}

/** Input leaves the phone on this thread, so the scheduler should not let UI work delay it. */
private fun urgentThread(task: Runnable) = Thread({
    // Running at normal priority beats not running, so a device that refuses is not an error.
    runCatching { Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY) }
    task.run()
}, "confey-pad")

class AppViewModel(app: Application) : AndroidViewModel(app) {
    private val _ui = MutableStateFlow(UiState())
    val ui = _ui.asStateFlow()

    private var confey: Confey? = null
    private var session: PlaySession? = null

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
        if (!_ui.value.screen.acceptsInvite) return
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
        session?.end()
        session = null
        _ui.update { it.copy(screen = Screen.Home, message = message) }
        refresh()
    }

    private fun play(opened: PadConnection, name: String) {
        val app = getApplication<Application>()
        val sender = Executors.newSingleThreadExecutor(::urgentThread).asCoroutineDispatcher()
        val job = viewModelScope.launch(Dispatchers.IO, CoroutineStart.LAZY) {
            launch(sender) {
                for (state in outbox) {
                    try {
                        opened.setState(state)
                    } catch (_: Exception) {
                        // A lost link is detected by watchLink below.
                    }
                }
            }
            watchLink(opened)
        }
        session = PlaySession(
            opened,
            job,
            listOf(
                sender,
                WifiPlayLock(app.getSystemService(WifiManager::class.java)),
                NetworkWatch(app.getSystemService(ConnectivityManager::class.java), opened::nudge),
            ),
        )
        _ui.update { it.copy(screen = Screen.Playing(name), message = null) }
        job.start()
    }

    private suspend fun watchLink(opened: PadConnection) {
        while (true) {
            delay(LINK_POLL_MS)
            val playing = _ui.value.screen as? Screen.Playing ?: return
            val next = playing.after(opened.linkState())
            if (next == null) {
                withContext(Dispatchers.Main) { disconnect("Connection to the PC was lost.") }
                return
            }
            if (next != playing) _ui.update { if (it.screen == playing) it.copy(screen = next) else it }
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
        session?.end()
        confey?.close()
    }
}
