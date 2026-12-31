// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey

import android.net.wifi.WifiManager
import android.os.Build

/** Keeps Wi-Fi out of power saving while held, because power saving delays packets and shows up as input lag. */
class WifiPlayLock(wifi: WifiManager) : AutoCloseable {
    private val lock = wifi.createWifiLock(mode(), "confey").apply {
        setReferenceCounted(false)
        acquire()
    }

    override fun close() {
        if (lock.isHeld) lock.release()
    }

    private companion object {
        fun mode() =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                WifiManager.WIFI_MODE_FULL_LOW_LATENCY
            } else {
                @Suppress("DEPRECATION")
                WifiManager.WIFI_MODE_FULL_HIGH_PERF
            }
    }
}
