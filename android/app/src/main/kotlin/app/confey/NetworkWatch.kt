// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey

import android.net.ConnectivityManager
import android.net.Network

/** Calls [onAvailable] whenever the phone gets a default network, e.g. Wi-Fi coming back. */
class NetworkWatch(
    private val connectivity: ConnectivityManager,
    onAvailable: () -> Unit,
) : AutoCloseable {
    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = onAvailable()
    }

    init {
        connectivity.registerDefaultNetworkCallback(callback)
    }

    override fun close() = connectivity.unregisterNetworkCallback(callback)
}
