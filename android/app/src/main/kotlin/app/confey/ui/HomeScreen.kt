// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.confey.UiState
import app.confey.matches
import uniffi.confey_ffi.SavedPc

@Composable
fun HomeScreen(
    state: UiState,
    onConnect: (SavedPc) -> Unit,
    onForget: (SavedPc) -> Unit,
    onPair: () -> Unit,
    onRefresh: () -> Unit,
) {
    Column(Modifier.fillMaxSize().padding(24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text("confey", style = MaterialTheme.typography.headlineMedium, modifier = Modifier.weight(1f))
            if (state.busy) CircularProgressIndicator(Modifier.padding(end = 12.dp))
            OutlinedButton(onClick = onRefresh, enabled = !state.busy) { Text("Refresh") }
            Button(onClick = onPair, enabled = !state.busy, modifier = Modifier.padding(start = 8.dp)) {
                Text("Pair new PC")
            }
        }
        state.message?.let { Text(it, color = MaterialTheme.colorScheme.error) }

        if (state.saved.isEmpty()) {
            Text(
                "No PC paired yet. Run `confey-host run --pair` on your PC and scan the QR code it shows.",
                style = MaterialTheme.typography.bodyLarge,
            )
        }
        LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(state.saved, key = { it.keyHex }) { pc ->
                val online = state.nearby.any { it.matches(pc) }
                Card(Modifier.fillMaxWidth()) {
                    Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(pc.name, style = MaterialTheme.typography.titleMedium)
                            Text(
                                (if (online) "On the network" else "Not seen on the network") +
                                    "  \u00b7  " + pc.keyHex.take(16),
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                        TextButton(onClick = { onForget(pc) }, enabled = !state.busy) { Text("Forget") }
                        Button(onClick = { onConnect(pc) }, enabled = !state.busy) { Text("Connect") }
                    }
                }
            }
        }
    }
}
