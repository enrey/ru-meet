package io.github.enrey.rumeet.phone

import android.text.format.DateUtils
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

@Composable
fun SyncScreen(app: RuMeet, state: PhoneState, back: () -> Unit) {
    val settings = state.settings
    Column(
        Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(18.dp, 8.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Header("Синхронизация", start = { Glyph(R.drawable.back, "Назад к списку", onClick = back) })
        Card {
            val login = !state.loggedIn || state.problem == Problem.Login || state.loginEnds
            if (state.loggedIn) {
                val until = DateUtils.formatDateTime(LocalContext.current, state.loginUntil, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_YEAR)
                Text(if (state.problem == Problem.Login) problemText(Problem.Login) else "Яндекс Диск подключён до $until", style = MaterialTheme.typography.titleMedium)
            } else {
                Text("Яндекс Диск отключён", style = MaterialTheme.typography.titleMedium)
            }
            Note("Приложение видит только свою папку «Приложения / Ru-Meet».")
            if (login) LoginForm(app)
        }
        Card {
            Toggle("Скачивать новое сразу", "Чтобы слушать без интернета", settings.auto) { app.change(settings.copy(auto = it)) }
            Toggle("Только по Wi-Fi", "Мобильный трафик не тратится, пока вы сами не нажмёте «Скачать»", settings.wifiOnly) { app.change(settings.copy(wifiOnly = it)) }
            Toggle("Удалять прослушанное", "С телефона через 7 дней, на Диске останется", settings.clean) { app.change(settings.copy(clean = it)) }
        }
        Card {
            val items = state.library.items
            val own = items.filter { it.id in state.ready }
            Text(if (own.isEmpty()) "На телефоне пусто" else "${megabytes(own.sumOf { it.bytes })} на телефоне", style = MaterialTheme.typography.titleMedium)
            if (items.isNotEmpty()) Track(own.size / items.size.toFloat(), height = 12.dp, on = Lime)
            Note("Скачано ${own.size} из ${items.size} пересказов")
        }
        if (state.loggedIn) {
            Wide("Выйти из Яндекса", Modifier.fillMaxWidth(), onClick = app::logOut)
            Note("Скачанные пересказы останутся на телефоне.")
        }
    }
}

@Composable
private fun Card(content: @Composable ColumnScope.() -> Unit) {
    Surface(Modifier.fillMaxWidth(), RoundedCornerShape(16.dp), border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant)) {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(8.dp), content = content)
    }
}

@Composable
private fun Note(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun Toggle(title: String, note: String, on: Boolean, change: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 60.dp).toggleable(on, role = Role.Switch, onValueChange = change),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Note(note)
        }
        Switch(on, null)
    }
}
