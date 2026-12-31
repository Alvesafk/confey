// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import app.confey.R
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
    Box(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.TopCenter) {
        LazyColumn(
            Modifier.widthIn(max = 640.dp).fillMaxSize(),
            contentPadding = PaddingValues(24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item { Header(state.busy, onPair, onRefresh) }
            state.message?.let { item { Text(it, color = MaterialTheme.colorScheme.error) } }
            if (state.saved.isEmpty()) {
                item {
                    Text(
                        "No PC paired yet. Run `confey-host run --pair` on your PC and scan the QR code it shows.",
                        style = MaterialTheme.typography.bodyLarge,
                    )
                }
            }
            items(state.saved, key = { it.keyHex }) { pc ->
                PcCard(
                    pc = pc,
                    online = state.nearby.any { it.matches(pc) },
                    busy = state.busy,
                    onConnect = { onConnect(pc) },
                    onForget = { onForget(pc) },
                )
            }
        }
    }
}

@Composable
private fun Header(busy: Boolean, onPair: () -> Unit, onRefresh: () -> Unit) {
    FlowRow(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalArrangement = Arrangement.spacedBy(8.dp),
        itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        Image(painterResource(R.drawable.confey_logo), contentDescription = "Confey", Modifier.width(160.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (busy) CircularProgressIndicator(Modifier.padding(end = 4.dp))
            OutlinedButton(onClick = onRefresh, enabled = !busy) { Text("Refresh") }
            Button(onClick = onPair, enabled = !busy) { Text("Pair new PC") }
        }
    }
}

@Composable
private fun PcCard(pc: SavedPc, online: Boolean, busy: Boolean, onConnect: () -> Unit, onForget: () -> Unit) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.fillMaxWidth().padding(12.dp)) {
            Column(Modifier.padding(horizontal = 8.dp, vertical = 4.dp)) {
                Text(pc.name, style = MaterialTheme.typography.titleMedium)
                Text(
                    (if (online) "On the network" else "Not seen on the network") +
                        "  \u00b7  " + pc.keyHex.take(16),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Row(Modifier.align(Alignment.End).padding(top = 8.dp)) {
                // Orange text does not have enough contrast on a card at this size.
                TextButton(
                    onClick = onForget,
                    enabled = !busy,
                    colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onSurfaceVariant),
                ) { Text("Forget") }
                Button(onClick = onConnect, enabled = !busy) { Text("Connect") }
            }
        }
    }
}
