package io.github.enrey.rumeet.phone

import android.content.ComponentName
import android.os.Bundle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import io.github.enrey.rumeet.core.Item
import io.github.enrey.rumeet.core.blockAt
import io.github.enrey.rumeet.core.secondsOf

enum class Sleep(val label: String, val minutes: Int) {
    Off("Без таймера", 0),
    Paragraph("До конца абзаца", 0),
    Quarter("15 минут", 15),
    Half("30 минут", 30),
    Long("45 минут", 45),
}

class Playback(private val app: RuMeet) : Player.Listener {
    private var future: ListenableFuture<MediaController>? = null
    private var controller: MediaController? = null

    var itemId by mutableStateOf<String?>(null)
        private set
    var playing by mutableStateOf(false)
        private set
    var seconds by mutableFloatStateOf(0f)
        private set
    var sleep by mutableStateOf(Sleep.Off)
        private set
    var reading by mutableStateOf(false)
        private set
    var step = 100L

    fun connect() {
        val token = SessionToken(app, ComponentName(app, PlaybackService::class.java))
        future = MediaController.Builder(app, token).buildAsync().also { pending ->
            pending.addListener({
                if (!pending.isCancelled) {
                    controller = runCatching { pending.get() }.getOrNull()?.also { it.addListener(this) }
                    refresh()
                }
            }, ContextCompat.getMainExecutor(app))
        }
    }

    fun disconnect() {
        stopReading()
        future?.let(MediaController::releaseFuture)
        future = null
        controller = null
    }

    override fun onEvents(player: Player, events: Player.Events) {
        if (events.contains(Player.EVENT_IS_PLAYING_CHANGED) && !player.isPlaying) sleep = Sleep.Off
        if (reading && player.isPlaying) {
            reading = false
            player.seekTo((seconds * 1000).toLong())
        }
        refresh()
    }

    fun refresh() {
        val player = controller ?: return
        itemId = player.currentMediaItem?.mediaId
        playing = player.isPlaying
        if (!reading) seconds = player.currentPosition / 1000f
    }

    fun open(item: Item, play: Boolean) {
        val player = controller ?: return
        if (player.currentMediaItem?.mediaId != item.id) {
            val place = app.state.value.places[item.id]?.takeIf { !it.done }
            val start = if (place == null) 0.0 else app.script(item)?.secondsOf(place) ?: 0.0
            player.setMediaItem(mediaItem(app, item), (start * 1000).toLong())
            player.setPlaybackSpeed(app.state.value.settings.speed)
            player.prepare()
        } else if (player.playbackState == Player.STATE_ENDED) {
            player.seekTo(0)
        }
        if (play) player.play()
        refresh()
    }

    fun toggle(item: Item) {
        if (playing && itemId == item.id) controller?.pause() else open(item, true)
    }

    fun seek(to: Double) {
        controller?.seekTo((to * 1000).toLong())
        seconds = to.toFloat()
        refresh()
    }

    fun back() = seek((seconds - 15.0).coerceAtLeast(0.0))

    fun forward() {
        val length = controller?.duration?.takeIf { it > 0 } ?: return
        seek((seconds + 30.0).coerceAtMost(length / 1000.0))
    }

    fun startReading() {
        controller?.pause()
        reading = true
    }

    fun show(at: Double) {
        seconds = at.toFloat()
    }

    fun stopReading(done: Boolean = false) {
        if (!reading) return
        reading = false
        val item = app.state.value.library.items.find { it.id == itemId } ?: return
        app.script(item)?.let { app.remember(item, it, seconds.toDouble(), done) }
        seek(if (done) 0.0 else seconds.toDouble())
        if (app.state.value.loggedIn) SyncWorker.now(app)
    }

    fun speed(value: Float) {
        controller?.setPlaybackSpeed(value)
        app.change(app.state.value.settings.copy(speed = value))
    }

    fun sleep(choice: Sleep) {
        val item = app.state.value.library.items.find { it.id == itemId } ?: return
        val script = app.script(item) ?: return
        val args = Bundle()
        if (choice.minutes > 0) args.putLong(SLEEP_AT, System.currentTimeMillis() + choice.minutes * 60_000L)
        if (choice == Sleep.Paragraph) {
            val end = script.blocks[script.blockAt(seconds.toDouble())].end
            args.putLong(SLEEP_POSITION, (end * 1000).toLong())
        }
        controller?.sendCustomCommand(SessionCommand(SLEEP, Bundle.EMPTY), args)
        sleep = choice
    }
}
