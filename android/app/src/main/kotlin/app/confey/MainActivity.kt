// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.Text
import uniffi.confey_ffi.Confey

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val saved = Confey(filesDir.path).savedPcs().size
        setContent { Text("confey: $saved saved PCs") }
    }
}
