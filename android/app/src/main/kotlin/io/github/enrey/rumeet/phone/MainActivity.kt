package io.github.enrey.rumeet.phone

import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.core.view.WindowCompat
import kotlinx.coroutines.delay

enum class Screen { Library, Player, Sync }

class MainActivity : ComponentActivity() {
    private val app get() = application as RuMeet
    private val playback by lazy { Playback(app) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (Build.VERSION.SDK_INT >= 29) window.isNavigationBarContrastEnforced = false
        setContent {
            val state by app.state.collectAsState()
            var screen by rememberSaveable { mutableStateOf(Screen.Library) }
            LaunchedEffect(playback.playing) {
                while (playback.playing) {
                    playback.refresh()
                    delay(playback.step)
                }
            }
            val light = !isSystemInDarkTheme()
            LaunchedEffect(light) {
                WindowCompat.getInsetsController(window, window.decorView).isAppearanceLightNavigationBars = light
            }
            BackHandler(screen != Screen.Library) { screen = Screen.Library }
            RuMeetTheme {
                CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onBackground) {
                    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).safeDrawingPadding()) {
                        val item = state.library.items.find { it.id == playback.itemId }
                        when {
                            !state.loggedIn && state.ready.isEmpty() -> Hello(app)
                            screen == Screen.Player && item != null -> PlayerScreen(app, state, item, playback) { screen = Screen.Library }
                            screen == Screen.Sync -> SyncScreen(app, state) { screen = Screen.Library }
                            else -> LibraryScreen(app, state, playback) { screen = it }
                        }
                    }
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        playback.connect()
        if (app.state.value.loggedIn) {
            SyncWorker.schedule(app)
            SyncWorker.now(app)
        }
    }

    override fun onStop() {
        playback.disconnect()
        super.onStop()
    }
}
