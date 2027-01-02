package io.github.enrey.rumeet.phone

import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.CommandButton
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import io.github.enrey.rumeet.core.Item
import io.github.enrey.rumeet.core.Script

private const val TICK = 500L
private const val SAVE_EVERY = 10
const val SLEEP = "sleep"
const val SLEEP_AT = "at"
const val SLEEP_POSITION = "position"

fun mediaItem(app: RuMeet, item: Item): MediaItem = MediaItem.Builder()
    .setMediaId(item.id)
    .setUri(Uri.fromFile(app.shelf.audio(item)))
    .setMediaMetadata(MediaMetadata.Builder().setTitle(item.title).setArtist("Ru-Meet").build())
    .build()

@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private val app get() = application as RuMeet
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var session: MediaSession
    private var item: Item? = null
    private var script: Script? = null
    private var ticks = 0
    private var sleepAt = 0L
    private var sleepPosition = 0L

    private val tick = object : Runnable {
        override fun run() {
            val player = session.player
            if (player.isPlaying) {
                ticks += 1
                if (ticks % SAVE_EVERY == 0) save(false)
                val late = sleepAt > 0 && System.currentTimeMillis() >= sleepAt
                val reached = sleepPosition > 0 && player.currentPosition >= sleepPosition
                if (late || reached) {
                    sleepAt = 0
                    sleepPosition = 0
                    player.pause()
                }
            }
            handler.postDelayed(this, TICK)
        }
    }

    private val listener = object : Player.Listener {
        override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
            item = app.state.value.library.items.find { it.id == mediaItem?.mediaId }
            script = item?.let(app::script)
            app.playing = item?.id
        }

        override fun onIsPlayingChanged(isPlaying: Boolean) {
            if (isPlaying) return
            val ended = session.player.playbackState == Player.STATE_ENDED
            save(ended)
            if (app.state.value.loggedIn) SyncWorker.now(app)
        }
    }

    private val callback = object : MediaSession.Callback {
        override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult {
            val commands = MediaSession.ConnectionResult.DEFAULT_SESSION_COMMANDS.buildUpon()
                .add(SessionCommand(SLEEP, Bundle.EMPTY))
                .build()
            return MediaSession.ConnectionResult.AcceptedResultBuilder(session).setAvailableSessionCommands(commands).build()
        }

        override fun onCustomCommand(
            session: MediaSession,
            controller: MediaSession.ControllerInfo,
            customCommand: SessionCommand,
            args: Bundle,
        ): ListenableFuture<SessionResult> {
            sleepAt = args.getLong(SLEEP_AT)
            sleepPosition = args.getLong(SLEEP_POSITION)
            return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
        }
    }

    override fun onCreate() {
        super.onCreate()
        val speech = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_SPEECH).build()
        val player = ExoPlayer.Builder(this)
            .setAudioAttributes(speech, true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_LOCAL)
            .setSeekBackIncrementMs(15_000)
            .setSeekForwardIncrementMs(30_000)
            .build()
        player.addListener(listener)
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        session = MediaSession.Builder(this, player)
            .setSessionActivity(open)
            .setCallback(callback)
            .setMediaButtonPreferences(
                listOf(
                    button(CommandButton.ICON_SKIP_BACK_15, Player.COMMAND_SEEK_BACK, "Назад на 15 секунд", CommandButton.SLOT_BACK),
                    button(CommandButton.ICON_SKIP_FORWARD_30, Player.COMMAND_SEEK_FORWARD, "Вперёд на 30 секунд", CommandButton.SLOT_FORWARD),
                ),
            )
            .build()
        handler.post(tick)
    }

    private fun button(icon: Int, command: Int, name: String, slot: Int): CommandButton =
        CommandButton.Builder(icon).setPlayerCommand(command).setDisplayName(name).setSlots(slot).build()

    private fun save(ended: Boolean) {
        val item = item ?: return
        val script = script ?: return
        if (session.player.currentMediaItem?.mediaId != item.id) return
        app.remember(item, script, session.player.currentPosition / 1000.0, ended)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession = session

    override fun onTaskRemoved(rootIntent: Intent?) {
        if (!session.player.isPlaying) stopSelf()
    }

    override fun onDestroy() {
        handler.removeCallbacks(tick)
        val finished = session.player.playbackState == Player.STATE_ENDED || app.state.value.places[item?.id]?.done == true
        if (!finished) save(false)
        app.playing = null
        session.player.release()
        session.release()
        super.onDestroy()
    }
}
