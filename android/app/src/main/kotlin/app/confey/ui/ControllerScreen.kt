// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.ui

import android.app.Activity
import android.content.pm.ActivityInfo
import android.view.HapticFeedbackConstants
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import app.confey.pad.Control
import app.confey.pad.PadButton
import app.confey.pad.PadModel
import app.confey.pad.TouchController
import app.confey.pad.defaultLayout
import uniffi.confey_ffi.GamepadState

/** The pad's neutral colours, taken from the theme. The face buttons keep the Xbox ones. */
private class PadColors(val background: Color, ink: Color, val labelFont: TextStyle) {
    val idle = ink.copy(alpha = 0.2f)
    val held = ink.copy(alpha = 0.6f)
    val outline = ink.copy(alpha = 0.53f)
    val label = ink
}

private fun faceColor(label: String) = when (label) {
    "A" -> Color(0xFF4CAF50)
    "B" -> Color(0xFFE53935)
    "X" -> Color(0xFF1E88E5)
    else -> Color(0xFFFDD835)
}

@Composable
fun ControllerScreen(reconnecting: Boolean, onState: (GamepadState) -> Unit, onExit: () -> Unit) {
    val view = LocalView.current
    val pad = remember { PadModel() }
    val controller = remember {
        TouchController(pad, emptyList(), onGrab = {
            view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
        })
    }
    var redraw by remember { mutableIntStateOf(0) }
    val measurer = rememberTextMeasurer()

    BackHandler(onBack = onExit)

    DisposableEffect(view) {
        val activity = view.context as Activity
        val window = activity.window
        // The pad layout is landscape only; every other screen follows the device.
        activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        val insets = WindowCompat.getInsetsController(window, view)
        insets.hide(WindowInsetsCompat.Type.systemBars())
        view.keepScreenOn = true
        onDispose {
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            view.keepScreenOn = false
            insets.show(WindowInsetsCompat.Type.systemBars())
            controller.cancelAll()
            onState(pad.snapshot())
        }
    }

    // Letting go of everything when the app is hidden prevents a stuck button on the PC.
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE && controller.cancelAll()) {
                onState(pad.snapshot())
                redraw++
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }

    val theme = MaterialTheme.colorScheme
    val colors = PadColors(theme.background, theme.onBackground, MaterialTheme.typography.labelLarge)

    BoxWithConstraints(Modifier.fillMaxSize()) {
        Canvas(
            Modifier
                .fillMaxSize()
                .onSizeChanged { controller.setControls(defaultLayout(it.width.toFloat(), it.height.toFloat())) }
                .pointerInput(controller) {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent()
                            var changed = false
                            for (touch in event.changes) {
                                val id = touch.id.value
                                val at = touch.position
                                changed = when {
                                    !touch.previousPressed && touch.pressed -> controller.pointerDown(id, at.x, at.y)
                                    touch.previousPressed && !touch.pressed -> controller.pointerUp(id)
                                    touch.pressed -> controller.pointerMove(id, at.x, at.y)
                                    else -> false
                                } || changed
                                touch.consume()
                            }
                            if (changed) onState(pad.snapshot())
                            redraw++
                        }
                    }
                },
        ) {
            redraw.let { }
            drawRect(colors.background)
            defaultLayout(size.width, size.height).forEach { drawControl(it, controller, measurer, colors) }
        }
        if (reconnecting) {
            // Just below Back and Start, in a gap of the default layout.
            ReconnectingBanner(Modifier.align(Alignment.TopCenter).padding(top = maxHeight * 0.18f))
        }
    }
}

/** Has no pointer input of its own, so touches on it still reach the pad underneath. */
@Composable
private fun ReconnectingBanner(modifier: Modifier) {
    val colors = MaterialTheme.colorScheme
    Column(
        modifier
            .background(colors.surfaceContainerHigh.copy(alpha = 0.9f), RoundedCornerShape(50))
            .padding(horizontal = 20.dp, vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text("Reconnecting…", color = colors.onSurface, style = MaterialTheme.typography.labelLarge)
        LinearProgressIndicator(Modifier.padding(top = 6.dp).width(120.dp))
    }
}

private fun DrawScope.drawControl(
    control: Control,
    controller: TouchController,
    measurer: TextMeasurer,
    colors: PadColors,
) {
    when (control) {
        is Control.Round -> {
            val held = controller.isHeld(control)
            val c = Offset(control.area.cx, control.area.cy)
            drawCircle(faceColor(control.label).copy(alpha = if (held) 0.95f else 0.45f), control.area.r, c)
            drawCircle(colors.outline, control.area.r, c, style = Stroke(3f))
            label(measurer, control.label, c, colors.labelFont.copy(color = Color.White, fontSize = 34.sp))
        }
        is Control.Rect -> {
            drawBox(control.area, controller.isHeld(control), colors)
            label(measurer, control.label, boxCentre(control.area), colors.labelFont.copy(color = colors.label, fontSize = 22.sp))
        }
        is Control.Trigger -> {
            drawBox(control.area, controller.isHeld(control), colors)
            label(measurer, control.label, boxCentre(control.area), colors.labelFont.copy(color = colors.label, fontSize = 22.sp))
        }
        is Control.DPad -> drawDPad(control, controller, colors)
        is Control.Stick -> drawStick(control, controller, colors)
    }
}

private fun boxCentre(b: app.confey.pad.Box) = Offset((b.left + b.right) / 2, (b.top + b.bottom) / 2)

private fun DrawScope.drawBox(box: app.confey.pad.Box, held: Boolean, colors: PadColors) {
    val corner = CornerRadius(18f, 18f)
    val topLeft = Offset(box.left, box.top)
    val size = Size(box.right - box.left, box.bottom - box.top)
    drawRoundRect(if (held) colors.held else colors.idle, topLeft, size, corner)
    drawRoundRect(colors.outline, topLeft, size, corner, style = Stroke(3f))
}

private fun DrawScope.label(measurer: TextMeasurer, text: String, centre: Offset, style: TextStyle) {
    val layout = measurer.measure(text, style)
    drawText(layout, topLeft = Offset(centre.x - layout.size.width / 2f, centre.y - layout.size.height / 2f))
}

private fun DrawScope.drawDPad(control: Control.DPad, controller: TouchController, colors: PadColors) {
    val a = control.area
    val c = Offset(a.cx, a.cy)
    val arm = a.r * 0.36f
    fun part(mask: Int, dx: Float, dy: Float) {
        val half = arm
        val centre = Offset(c.x + dx * a.r * 0.62f, c.y + dy * a.r * 0.62f)
        val color = if (controller.isPressed(mask)) colors.held else colors.idle
        drawRoundRect(color, Offset(centre.x - half, centre.y - half), Size(half * 2, half * 2), CornerRadius(14f, 14f))
        drawRoundRect(colors.outline, Offset(centre.x - half, centre.y - half), Size(half * 2, half * 2), CornerRadius(14f, 14f), style = Stroke(3f))
    }
    part(PadButton.DPAD_UP, 0f, -1f)
    part(PadButton.DPAD_DOWN, 0f, 1f)
    part(PadButton.DPAD_LEFT, -1f, 0f)
    part(PadButton.DPAD_RIGHT, 1f, 0f)
}

private fun DrawScope.drawStick(control: Control.Stick, controller: TouchController, colors: PadColors) {
    val active = controller.stickDisplay(control.left)
    val home = Offset(control.home.cx, control.home.cy)
    val r = control.home.r
    if (active == null) {
        drawCircle(colors.idle, r, home)
        drawCircle(colors.outline, r, home, style = Stroke(3f))
        drawCircle(colors.idle, r * 0.45f, home)
    } else {
        val base = Offset(active.centerX, active.centerY)
        drawCircle(colors.idle, r, base)
        drawCircle(colors.outline, r, base, style = Stroke(3f))
        drawCircle(colors.held, r * 0.45f, Offset(active.knobX, active.knobY))
    }
}
