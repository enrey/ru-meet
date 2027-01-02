package io.github.enrey.rumeet.phone

import androidx.annotation.DrawableRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.enrey.rumeet.core.Item
import io.github.enrey.rumeet.core.Place
import io.github.enrey.rumeet.core.Script
import io.github.enrey.rumeet.core.secondsOf
import kotlin.math.roundToInt

fun clock(seconds: Double): String {
    val whole = seconds.coerceAtLeast(0.0).roundToInt()
    val minutes = whole / 60 % 60
    val rest = "%02d".format(whole % 60)
    return if (whole >= 3600) "${whole / 3600}:${"%02d".format(minutes)}:$rest" else "$minutes:$rest"
}

fun megabytes(bytes: Long): String = "${(bytes / 1_000_000.0).roundToInt().coerceAtLeast(1)} МБ"

fun heard(script: Script?, place: Place?): Double = if (script == null || place == null) 0.0 else script.secondsOf(place)

fun remaining(item: Item, seconds: Double, done: Boolean): String = when {
    done -> "Прослушано"
    seconds > 0 -> "Осталось ${clock(item.duration - seconds)}"
    else -> clock(item.duration)
}

@Composable
fun Glyph(@DrawableRes icon: Int, label: String, size: Dp = 48.dp, glyph: Dp = 24.dp, onClick: () -> Unit) {
    IconButton(onClick, Modifier.size(size)) { Icon(painterResource(icon), label, Modifier.size(glyph)) }
}

@Composable
fun PlayButton(playing: Boolean, size: Dp, back: Color = Lime, front: Color = Ink, onClick: () -> Unit) {
    val label = if (playing) "Пауза" else "Слушать"
    Box(
        Modifier.size(size).clip(CircleShape).background(back).clickable(role = Role.Button, onClickLabel = label, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(painterResource(if (playing) R.drawable.pause else R.drawable.play), label, Modifier.size(size * 0.46f), tint = front)
    }
}

@Composable
fun Track(part: Float, modifier: Modifier = Modifier, height: Dp = 4.dp, on: Color = MaterialTheme.colorScheme.onSurface, off: Color = MaterialTheme.colorScheme.surfaceVariant) {
    val shape = RoundedCornerShape(height / 2)
    Box(modifier.fillMaxWidth().size(height).clip(shape).background(off)) {
        Box(Modifier.fillMaxWidth(part.coerceIn(0f, 1f)).fillMaxHeight().background(on))
    }
}

@Composable
fun Header(title: String, start: @Composable () -> Unit, end: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        start()
        Text(title, Modifier.weight(1f), style = MaterialTheme.typography.headlineMedium)
        end()
    }
}

@Composable
fun Wide(label: String, modifier: Modifier = Modifier, main: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Button(
        onClick,
        modifier.heightIn(min = 48.dp),
        enabled = enabled,
        shape = RoundedCornerShape(12.dp),
        border = if (main) null else BorderStroke(1.dp, colors.outlineVariant),
        colors = if (main) ButtonDefaults.buttonColors() else ButtonDefaults.buttonColors(colors.surface, colors.onSurface),
    ) { Text(label, style = MaterialTheme.typography.labelLarge) }
}

fun problemText(problem: Problem): String = when (problem) {
    Problem.Login -> "Вход в Яндекс закончился, войдите ещё раз"
    Problem.Network -> "Нет связи с Яндекс Диском. Скачанное можно слушать"
    Problem.NewerFormat -> "Список записала более новая версия Ru-Meet. Обновите приложение"
    Problem.Disk -> "Яндекс Диск ответил ошибкой. Попробуем ещё раз позже"
}
