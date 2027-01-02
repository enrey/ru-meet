package io.github.enrey.rumeet.phone

import android.app.Application
import android.net.ConnectivityManager
import androidx.core.content.edit
import io.github.enrey.rumeet.core.Disk
import io.github.enrey.rumeet.core.DiskError
import io.github.enrey.rumeet.core.Item
import io.github.enrey.rumeet.core.Library
import io.github.enrey.rumeet.core.Login
import io.github.enrey.rumeet.core.LoginExpired
import io.github.enrey.rumeet.core.NewerFormat
import io.github.enrey.rumeet.core.Place
import io.github.enrey.rumeet.core.Places
import io.github.enrey.rumeet.core.Script
import io.github.enrey.rumeet.core.Shelf
import io.github.enrey.rumeet.core.latest
import io.github.enrey.rumeet.core.newVerifier
import io.github.enrey.rumeet.core.placeAt
import io.github.enrey.rumeet.core.readPlaces
import io.github.enrey.rumeet.core.writePlaces
import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

private const val OWN_PLACES = "state/phone.json"
private const val PC_PLACES = "state/pc.json"
private val KEEP_LISTENED = TimeUnit.DAYS.toMillis(7)
private val WARN_LOGIN = TimeUnit.DAYS.toMillis(14)

enum class View(val label: String) { Word("По слову"), Text("Текст"), Silent("Без звука") }

data class Settings(
    val auto: Boolean = true,
    val wifiOnly: Boolean = true,
    val clean: Boolean = false,
    val speed: Float = 1f,
    val view: View = View.Word,
    val wordsPerMinute: Int = 250,
)

data class PhoneState(
    val loggedIn: Boolean,
    val loginUntil: Long,
    val settings: Settings,
    val library: Library = Library(),
    val ready: Set<String> = emptySet(),
    val loading: Map<String, Float> = emptyMap(),
    val places: Map<String, Place> = emptyMap(),
    val syncing: Boolean = false,
    val syncedAt: Long = 0,
    val problem: Problem? = null,
) {
    val loginEnds: Boolean get() = loginUntil - System.currentTimeMillis() < WARN_LOGIN
}

enum class Problem { Login, Network, NewerFormat, Disk }

class RuMeet : Application() {
    private val prefs by lazy { getSharedPreferences("ru-meet", MODE_PRIVATE) }
    private val vault by lazy { Vault(prefs) }
    private val placesFile by lazy { File(filesDir, "places.json") }
    private val mutable by lazy { MutableStateFlow(load()) }

    val shelf by lazy { Shelf(File(filesDir, "recaps")) }
    val state: StateFlow<PhoneState> by lazy { mutable.asStateFlow() }

    @Volatile
    var playing: String? = null

    val verifier: String
        get() = prefs.getString("verifier", null) ?: newVerifier().also { prefs.edit { putString("verifier", it) } }

    private fun load(): PhoneState {
        val library = shelf.library() ?: Library()
        return PhoneState(
            loggedIn = vault.token != null,
            loginUntil = prefs.getLong("loginUntil", 0),
            settings = Settings(
                auto = prefs.getBoolean("auto", true),
                wifiOnly = prefs.getBoolean("wifiOnly", true),
                clean = prefs.getBoolean("clean", false),
                speed = prefs.getFloat("speed", 1f),
                view = View.entries.find { it.name == prefs.getString("view", null) } ?: View.Word,
                wordsPerMinute = prefs.getInt("wordsPerMinute", 250),
            ),
            library = library,
            ready = ready(library),
            places = runCatching { readPlaces(placesFile.readText()).items }.getOrDefault(emptyMap()),
            syncedAt = prefs.getLong("syncedAt", 0),
        )
    }

    private fun ready(library: Library) = library.items.filter(shelf::has).map { it.id }.toSet()

    fun logIn(code: String) {
        val login: Login = Disk().logIn(code, verifier)
        val until = System.currentTimeMillis() + TimeUnit.SECONDS.toMillis(login.expiresIn)
        vault.token = login.token
        prefs.edit {
            putLong("loginUntil", until)
            remove("verifier")
        }
        mutable.update { it.copy(loggedIn = true, loginUntil = until, problem = null) }
        SyncWorker.schedule(this)
        SyncWorker.now(this)
    }

    fun logOut() {
        SyncWorker.cancel(this)
        vault.token = null
        mutable.update { it.copy(loggedIn = false, problem = null) }
    }

    fun change(settings: Settings) {
        prefs.edit {
            putBoolean("auto", settings.auto)
            putBoolean("wifiOnly", settings.wifiOnly)
            putBoolean("clean", settings.clean)
            putFloat("speed", settings.speed)
            putString("view", settings.view.name)
            putInt("wordsPerMinute", settings.wordsPerMinute)
        }
        mutable.update { it.copy(settings = settings) }
    }

    fun script(item: Item): Script? = runCatching { shelf.script(item) }.getOrNull()

    fun remember(item: Item, script: Script, seconds: Double, done: Boolean) {
        val place = script.placeAt(seconds, done, System.currentTimeMillis())
        mutable.update { it.copy(places = it.places + (item.id to place)) }
        savePlaces()
    }

    @Synchronized
    private fun savePlaces() {
        val part = File(placesFile.path + ".part")
        part.writeText(writePlaces(Places(items = mutable.value.places)))
        part.renameTo(placesFile)
    }

    fun sync(wanted: String?): Boolean {
        val disk = Disk(vault.token ?: return true)
        mutable.update { it.copy(syncing = true) }
        return try {
            val library = shelf.refresh(disk, playing)
            mutable.update { it.copy(library = library, ready = ready(library)) }
            syncPlaces(disk)
            if (state.value.settings.clean) forgetListened(library)
            for (item in library.items) {
                if (item.id == wanted || fetchesItself(item)) fetch(disk, item)
            }
            val now = System.currentTimeMillis()
            prefs.edit { putLong("syncedAt", now) }
            mutable.update { it.copy(syncedAt = now, problem = null) }
            true
        } catch (error: Exception) {
            val problem = when (error) {
                is LoginExpired -> Problem.Login
                is NewerFormat -> Problem.NewerFormat
                is DiskError, is IllegalArgumentException -> Problem.Disk
                else -> Problem.Network
            }
            mutable.update { it.copy(problem = problem) }
            problem != Problem.Network
        } finally {
            mutable.update { it.copy(syncing = false, loading = emptyMap()) }
        }
    }

    private fun fetchesItself(item: Item): Boolean {
        val settings = state.value.settings
        if (!settings.auto || settings.clean && state.value.places[item.id]?.done == true) return false
        return !settings.wifiOnly || !getSystemService(ConnectivityManager::class.java).isActiveNetworkMetered
    }

    private fun fetch(disk: Disk, item: Item) {
        if (shelf.has(item)) return
        mutable.update { it.copy(loading = it.loading + (item.id to 0f)) }
        var shown = 0f
        shelf.fetch(disk, item) { bytes ->
            val part = bytes.toFloat() / item.bytes
            if (part - shown >= 0.01f) {
                shown = part
                mutable.update { it.copy(loading = it.loading + (item.id to part)) }
            }
        }
        mutable.update { it.copy(loading = it.loading - item.id, ready = it.ready + item.id) }
    }

    private fun syncPlaces(disk: Disk) {
        val own = disk.read(OWN_PLACES)?.let(::readPlaces)?.items.orEmpty()
        val pc = disk.read(PC_PLACES)?.let(::readPlaces)?.items.orEmpty()
        mutable.update { it.copy(places = latest(it.places, latest(own, pc))) }
        savePlaces()
        val known = state.value.library.items.map { it.id }.toSet()
        val places = state.value.places.filterKeys { it in known }
        if (places == own) return
        disk.makeFolder("state")
        disk.write(OWN_PLACES, writePlaces(Places(items = places)))
    }

    private fun forgetListened(library: Library) {
        val before = System.currentTimeMillis() - KEEP_LISTENED
        for (item in library.items) {
            val place = state.value.places[item.id] ?: continue
            if (place.done && place.updatedAt < before && item.id != playing) shelf.drop(item)
        }
        mutable.update { it.copy(ready = ready(library)) }
    }
}
