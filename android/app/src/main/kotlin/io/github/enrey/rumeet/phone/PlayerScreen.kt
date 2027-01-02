package io.github.enrey.rumeet.phone

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.enrey.rumeet.core.Item
import io.github.enrey.rumeet.core.at
import io.github.enrey.rumeet.core.beat
import io.github.enrey.rumeet.core.blockAt
import io.github.enrey.rumeet.core.flashes
import kotlinx.coroutines.delay

private val speeds = listOf(0.8f, 1f, 1.2f, 1.5f, 1.8f, 2f, 2.5f, 3f)
private val paces = listOf(150, 200, 250, 300, 350, 400, 450, 500, 600, 700, 800)
private const val HOLD = 4_000L

private enum class Choice { Speed, Sleep }

private fun speedText(speed: Float) = "${speed.toString().removeSuffix(".0").replace('.', ',')}×"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PlayerScreen(app: RuMeet, state: PhoneState, item: Item, playback: Playback, back: () -> Unit) {
    val script = remember(item.text) { app.script(item) }
    val blocks = script?.blocks.orEmpty()
    val at = playback.seconds.toDouble()
    val settings = state.settings
    val silent = settings.view == View.Silent
    val active = playback.playing || playback.reading
    val flashes = remember(script) { script?.flashes().orEmpty() }
    var read by remember { mutableIntStateOf(0) }
    val flash = flashes.getOrNull(if (playback.reading) read else flashes.at(at))
    val now = (if (playback.reading) flash?.block else null) ?: script?.takeIf { blocks.isNotEmpty() }?.blockAt(at) ?: 0
    val list = rememberLazyListState()
    val touched by list.interactionSource.collectIsDraggedAsState()
    var heldUntil by remember { mutableLongStateOf(0L) }
    var dragged by remember { mutableStateOf<Float?>(null) }
    var choice by remember { mutableStateOf<Choice?>(null) }

    LaunchedEffect(touched) { if (touched || heldUntil > 0) heldUntil = System.currentTimeMillis() + HOLD }
    LaunchedEffect(playback.reading, settings.wordsPerMinute) {
        if (!playback.reading) return@LaunchedEffect
        val beat = flashes.beat(settings.wordsPerMinute)
        var index = flashes.at(playback.seconds.toDouble())
        if (index >= flashes.lastIndex) index = 0
        while (index < flashes.size) {
            read = index
            playback.show(flashes[index].start)
            val shown = playback.seconds
            delay((beat * flashes[index].weight).toLong())
            index = if (playback.seconds == shown) index + 1 else flashes.at(playback.seconds.toDouble())
        }
        playback.stopReading(true)
    }
    val window = LocalView.current
    DisposableEffect(active && settings.view != View.Text) {
        window.keepScreenOn = active && settings.view != View.Text
        onDispose { window.keepScreenOn = false }
    }
    DisposableEffect(settings.view) {
        playback.step = if (settings.view == View.Word) 30L else 100L
        onDispose { playback.step = 100L }
    }
    DisposableEffect(Unit) { onDispose { playback.stopReading() } }
    val toggle = {
        when {
            playback.reading -> playback.stopReading()
            silent -> playback.startReading()
            else -> playback.toggle(item)
        }
    }
    val change = { view: View ->
        val going = active
        if (view != settings.view) {
            playback.stopReading()
            app.change(settings.copy(view = view))
            if (going && view == View.Silent) playback.startReading()
            if (going && silent) playback.open(item, true)
        }
    }
    var layout by remember { mutableStateOf<Pair<Int, TextLayoutResult>?>(null) }
    val line = layout?.takeIf { it.first == now && flash?.block == now }?.second?.let { shown ->
        shown.getLineTop(shown.getLineForOffset(flash!!.from.coerceAtMost(shown.layoutInput.text.length))).toInt()
    }
    LaunchedEffect(now, line, settings.view) {
        if (settings.view == View.Text && blocks.isNotEmpty() && !touched && System.currentTimeMillis() > heldUntil) {
            val third = list.layoutInfo.viewportSize.height / 3
            list.animateScrollToItem(now, if (line == null) 0 else line - third)
        }
    }

    Column(Modifier.fillMaxSize().padding(horizontal = 18.dp)) {
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Glyph(R.drawable.back, "Назад к списку", onClick = back)
            Column(Modifier.weight(1f)) {
                Text(item.title, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text("Абзац ${now + 1} из ${blocks.size}", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), Arrangement.spacedBy(8.dp)) {
            View.entries.forEach { view -> FilterChip(view == settings.view, { change(view) }, { Text(view.label) }) }
        }
        if (settings.view != View.Text && flash != null) {
            FlashView(flash, blocks[flash.block].text, active, Modifier.weight(1f), toggle)
        } else LazyColumn(Modifier.weight(1f).fillMaxWidth(), list) {
            itemsIndexed(blocks) { index, block ->
                val word = flash?.takeIf { index == now && it.block == now }
                val mark = MaterialTheme.colorScheme.tertiaryContainer
                Text(
                    buildAnnotatedString {
                        append(block.text)
                        if (word != null) addStyle(SpanStyle(background = mark), word.from, word.to)
                    },
                    Modifier.fillMaxWidth().clickable(onClickLabel = "Слушать отсюда") {
                        heldUntil = 0
                        playback.seek(block.start)
                        playback.open(item, true)
                    }.padding(vertical = 8.dp),
                    fontSize = 21.sp,
                    lineHeight = 31.sp,
                    onTextLayout = { if (index == now) layout = index to it },
                    color = if (index == now) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        val length = item.duration.toFloat().coerceAtLeast(1f)
        Slider(
            (dragged ?: playback.seconds).coerceIn(0f, length),
            { dragged = it },
            Modifier.fillMaxWidth().semantics { contentDescription = "Место в пересказе" },
            onValueChangeFinished = {
                dragged?.let { playback.seek(it.toDouble()) }
                dragged = null
            },
            valueRange = 0f..length,
            colors = SliderDefaults.colors(
                thumbColor = MaterialTheme.colorScheme.onSurface,
                activeTrackColor = MaterialTheme.colorScheme.onSurface,
                inactiveTrackColor = MaterialTheme.colorScheme.surfaceVariant,
            ),
        )
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            val shown = (dragged ?: playback.seconds).toDouble()
            Text(clock(shown), style = MaterialTheme.typography.bodyMedium)
            val left = if (silent) {
                flashes.drop(flashes.at(shown)).sumOf { it.weight } * flashes.beat(settings.wordsPerMinute) / 1000
            } else {
                (item.duration - shown) / settings.speed
            }
            Text("−${clock(left)}", style = MaterialTheme.typography.bodyMedium)
        }
        Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Glyph(R.drawable.previous, "Предыдущий абзац", 56.dp, 30.dp) {
                if (blocks.isNotEmpty()) playback.seek(blocks[if (at - blocks[now].start > 3) now else (now - 1).coerceAtLeast(0)].start)
            }
            Box(contentAlignment = Alignment.Center) {
                Glyph(R.drawable.back15, "Назад на 15 секунд", 56.dp, 38.dp, playback::back)
                Text("15", fontSize = 11.sp, fontWeight = FontWeight.Bold)
            }
            PlayButton(active, 80.dp, onClick = toggle)
            Box(contentAlignment = Alignment.Center) {
                Glyph(R.drawable.forward30, "Вперёд на 30 секунд", 56.dp, 38.dp, playback::forward)
                Text("30", fontSize = 11.sp, fontWeight = FontWeight.Bold)
            }
            Glyph(R.drawable.next, "Следующий абзац", 56.dp, 30.dp) { blocks.getOrNull(now + 1)?.let { playback.seek(it.start) } }
        }
        Row(Modifier.fillMaxWidth().padding(bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
            if (silent) {
                Pace("${settings.wordsPerMinute} слов в минуту", paces.indexOf(settings.wordsPerMinute), paces.lastIndex, Modifier.weight(1f), { choice = Choice.Speed }) {
                    app.change(settings.copy(wordsPerMinute = paces[it]))
                }
            } else {
                Pace(speedText(settings.speed), speeds.indexOf(settings.speed), speeds.lastIndex, Modifier.weight(1f), { choice = Choice.Speed }) {
                    playback.speed(speeds[it])
                }
            }
            if (!silent) Wide(if (playback.sleep == Sleep.Off) "Таймер сна" else playback.sleep.label, Modifier.weight(1f)) { choice = Choice.Sleep }
        }
    }

    when (choice) {
        Choice.Speed -> if (silent) {
            Choices("Слов в минуту", paces.map(Int::toString), paces.indexOf(settings.wordsPerMinute), { choice = null }) {
                app.change(settings.copy(wordsPerMinute = paces[it]))
            }
        } else Choices("Скорость", speeds.map(::speedText), speeds.indexOf(settings.speed), { choice = null }) { playback.speed(speeds[it]) }
        Choice.Sleep -> Choices("Остановить", Sleep.entries.map { it.label }, playback.sleep.ordinal, { choice = null }) { playback.sleep(Sleep.entries[it]) }
        null -> Unit
    }
}

@Composable
private fun Pace(label: String, index: Int, last: Int, modifier: Modifier, open: () -> Unit, set: (Int) -> Unit) {
    Surface(modifier, RoundedCornerShape(12.dp), border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant)) {
        Row(Modifier.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton({ set(index - 1) }, Modifier.semantics { contentDescription = "Медленнее" }, enabled = index > 0) { Sign("−", index > 0) }
            Text(
                label,
                Modifier.weight(1f).clickable(onClickLabel = "Выбрать скорость", onClick = open).padding(vertical = 12.dp),
                style = MaterialTheme.typography.labelLarge,
                textAlign = TextAlign.Center,
            )
            TextButton({ set(index + 1) }, Modifier.semantics { contentDescription = "Быстрее" }, enabled = index < last) { Sign("+", index < last) }
        }
    }
}

@Composable
private fun Sign(text: String, enabled: Boolean) =
    Text(text, fontSize = 22.sp, color = if (enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.outlineVariant)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Choices(title: String, options: List<String>, chosen: Int, close: () -> Unit, choose: (Int) -> Unit) {
    ModalBottomSheet(close) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 18.dp, end = 18.dp, bottom = 24.dp)) {
            Text(title, Modifier.padding(bottom = 10.dp), style = MaterialTheme.typography.titleLarge)
            options.forEachIndexed { index, option ->
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 50.dp).clickable {
                        choose(index)
                        close()
                    },
                    Arrangement.SpaceBetween,
                    Alignment.CenterVertically,
                ) {
                    Text(option, fontWeight = if (index == chosen) FontWeight.Bold else null)
                    if (index == chosen) Text("выбрано", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}
