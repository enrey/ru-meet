package io.github.enrey.rumeet.phone

import android.text.format.DateUtils
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.enrey.rumeet.core.Item

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LibraryScreen(app: RuMeet, state: PhoneState, playback: Playback, go: (Screen) -> Unit) {
    var folder by rememberSaveable { mutableStateOf<String?>(null) }
    val folders = state.library.folders
    val chosen = folder.takeIf { id -> folders.any { it.id == id } }
    val shown = state.library.items.filter { chosen == null || it.folderId == chosen }
    val current = state.library.items.find { it.id == playback.itemId && (playback.playing || state.places[it.id]?.done != true) }
    val last = current ?: state.library.items
        .filter { it.id in state.ready && state.places[it.id]?.done == false }
        .maxByOrNull { state.places.getValue(it.id).updatedAt }

    Column(Modifier.fillMaxSize()) {
        PullToRefreshBox(state.syncing, { SyncWorker.now(app) }, Modifier.weight(1f)) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(18.dp, 8.dp, 18.dp, 24.dp)) {
                item {
                    Header(
                        "Пересказы",
                        start = {
                            Box(Modifier.size(34.dp).background(Ink, RoundedCornerShape(8.dp)), contentAlignment = Alignment.Center) {
                                Icon(painterResource(R.drawable.wave), null, Modifier.size(22.dp), tint = Lime)
                            }
                        },
                        end = { Glyph(R.drawable.settings, "Синхронизация и настройки") { go(Screen.Sync) } },
                    )
                    Text(
                        syncLine(state),
                        Modifier.padding(bottom = 14.dp),
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (state.problem == null) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                    )
                    if (last != null) Continue(app, state, last, playback) { go(Screen.Player) }
                    if (folders.isNotEmpty()) {
                        Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                            FilterChip(chosen == null, { folder = null }, { Text("Все") })
                            for (one in folders) FilterChip(chosen == one.id, { folder = one.id }, { Text(one.name) })
                        }
                    }
                }
                items(shown, key = { it.id }) { Row(app, state, it, playback) { go(Screen.Player) } }
                if (state.library.items.isEmpty()) {
                    item {
                        Text(
                            "Пока пусто. В Ru-Meet на компьютере откройте «Пересказы» и нажмите «На телефон» у нужного пересказа.",
                            Modifier.padding(vertical = 24.dp),
                            style = MaterialTheme.typography.bodyLarge,
                        )
                    }
                }
            }
        }
    }
}

private fun syncLine(state: PhoneState): String = when {
    !state.loggedIn -> "Яндекс Диск отключён"
    state.problem != null -> problemText(state.problem)
    state.syncing -> "Проверяем Диск…"
    state.syncedAt == 0L -> "Ещё не обновлялось"
    else -> "Обновлено ${DateUtils.getRelativeTimeSpanString(state.syncedAt, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString().lowercase()}"
}

@Composable
private fun position(app: RuMeet, state: PhoneState, item: Item, playback: Playback): Double {
    val script = remember(item.text, item.id in state.ready) { app.script(item) }
    return if (playback.itemId == item.id) playback.seconds.toDouble() else heard(script, state.places[item.id])
}

@Composable
private fun Continue(app: RuMeet, state: PhoneState, item: Item, playback: Playback, open: () -> Unit) {
    val at = position(app, state, item, playback)
    val playing = playback.playing && playback.itemId == item.id
    Column(
        Modifier.fillMaxWidth().padding(bottom = 20.dp).clip(RoundedCornerShape(20.dp)).background(Lime)
            .clickable {
                playback.open(item, false)
                open()
            }
            .padding(18.dp),
    ) {
        Text(if (at > 0) "Продолжить, осталось ${clock(item.duration - at)}" else "Слушать, ${clock(item.duration)}", style = MaterialTheme.typography.labelLarge, color = Ink)
        Text(item.title, Modifier.padding(top = 4.dp, bottom = 20.dp), style = MaterialTheme.typography.headlineMedium, color = Ink, maxLines = 3, overflow = TextOverflow.Ellipsis)
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
            PlayButton(playing, 60.dp, back = Ink, front = Lime) { playback.toggle(item) }
            Track((at / item.duration).toFloat(), Modifier.weight(1f), 6.dp, Ink, Color(0x380D0E10))
        }
    }
}

@Composable
private fun Row(app: RuMeet, state: PhoneState, item: Item, playback: Playback, open: () -> Unit) {
    val ready = item.id in state.ready
    val loading = state.loading[item.id]
    val at = position(app, state, item, playback)
    val done = state.places[item.id]?.done == true && !(playback.itemId == item.id && playback.playing)
    Row(
        Modifier.fillMaxWidth().clickable {
            if (ready) {
                playback.open(item, false)
                open()
            } else if (loading == null) {
                SyncWorker.now(app, item.id)
            }
        }.padding(vertical = 14.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(item.title, style = MaterialTheme.typography.titleMedium, color = if (done) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface)
            Text(
                when {
                    loading != null -> "Загружается, ${(loading * 100).toInt()}%"
                    !ready -> "На Диске, ${megabytes(item.bytes)}"
                    else -> remaining(item, at, done)
                },
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (ready && at > 0 && !done) Track((at / item.duration).toFloat(), Modifier.padding(top = 8.dp).widthIn(max = 210.dp))
        }
        when {
            loading != null -> Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                CircularProgressIndicator({ loading }, Modifier.size(26.dp).semantics { contentDescription = "Загружается" }, color = MaterialTheme.colorScheme.onSurface)
            }
            !ready -> Glyph(R.drawable.cloud, "Скачать: ${item.title}") { SyncWorker.now(app, item.id) }
            done -> Glyph(R.drawable.done, "Слушать ещё раз: ${item.title}") { playback.toggle(item) }
            playback.playing && playback.itemId == item.id -> Glyph(R.drawable.pause, "Пауза: ${item.title}") { playback.toggle(item) }
            else -> Glyph(R.drawable.play, "Слушать: ${item.title}") { playback.toggle(item) }
        }
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
}
