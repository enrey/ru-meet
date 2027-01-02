package io.github.enrey.rumeet.phone

import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import io.github.enrey.rumeet.core.WrongCode
import io.github.enrey.rumeet.core.loginUrl
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun Hello(app: RuMeet) {
    Column(Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState())) {
        Row(
            Modifier.fillMaxWidth().height(300.dp).background(Lime),
            Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally),
            Alignment.CenterVertically,
        ) {
            for (height in listOf(52, 110, 170, 230, 150, 96, 48)) {
                Box(Modifier.size(22.dp, height.dp).background(Ink, RoundedCornerShape(11.dp)))
            }
        }
        Column(Modifier.padding(18.dp), Arrangement.spacedBy(14.dp)) {
            Text("Слушайте то, что подготовили на компьютере", style = MaterialTheme.typography.headlineLarge)
            Text(
                "Войдите в тот же Яндекс, что и в Ru-Meet на компьютере. Приложение увидит на Диске только свою папку.",
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            LoginForm(app)
        }
    }
}

@Composable
fun LoginForm(app: RuMeet) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var opened by rememberSaveable { mutableStateOf(false) }
    var code by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Wide(if (opened) "Открыть страницу Яндекса ещё раз" else "Войти через Яндекс", Modifier.fillMaxWidth(), main = !opened) {
            runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, loginUrl(app.verifier).toUri())) }
                .onSuccess { opened = true }
                .onFailure { error = "На телефоне нет браузера" }
        }
        if (opened) {
            OutlinedTextField(
                code,
                { code = it },
                Modifier.fillMaxWidth(),
                label = { Text("Код со страницы Яндекса") },
                singleLine = true,
                isError = error != null,
            )
            Wide(if (busy) "Подключаем…" else "Подключить", Modifier.fillMaxWidth(), main = true, enabled = !busy && code.isNotBlank()) {
                busy = true
                error = null
                scope.launch {
                    val result = withContext(Dispatchers.IO) { runCatching { app.logIn(code) } }
                    busy = false
                    error = result.exceptionOrNull()?.let {
                        if (it is WrongCode) "Код не подошёл или устарел, получите новый" else "Нет связи с Яндексом, проверьте интернет"
                    }
                }
            }
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
}
