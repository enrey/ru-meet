package io.github.enrey.rumeet.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

const val FORMAT_VERSION = 1

internal val json = Json {
    ignoreUnknownKeys = true
    encodeDefaults = true
}

@Serializable
data class Library(val updatedAt: String? = null, val folders: List<Folder> = emptyList(), val items: List<Item> = emptyList())

@Serializable
data class Folder(val id: String, val name: String)

@Serializable
data class Item(
    val id: String,
    val title: String,
    val recap: String? = null,
    val folderId: String? = null,
    val duration: Double,
    val bytes: Long,
    val audio: String,
    val text: String,
    val sentAt: String? = null,
)

@Serializable
data class Script(val blocks: List<Block>)

@Serializable
data class Block(val start: Double, val end: Double, val text: String, val words: List<List<Double>> = emptyList()) {
    fun wordAt(seconds: Double): IntRange? {
        val word = words.lastOrNull { it.size == 4 && it[0] <= seconds } ?: return null
        val from = word[2].toInt()
        val to = word[3].toInt()
        return if (from in 0..<to && to <= text.length) from..<to else null
    }
}

class NewerFormat : Exception("The files on Yandex Disk were written by a newer Ru-Meet")

private fun checked(raw: String): String {
    val version = json.parseToJsonElement(raw).jsonObject["version"]?.jsonPrimitive?.int
    require(version != null) { "The file has no version" }
    if (version > FORMAT_VERSION) throw NewerFormat()
    return raw
}

fun readLibrary(raw: String): Library {
    val library = json.decodeFromString<Library>(checked(raw))
    val voiceovers = library.items.groupingBy { it.recap }.eachCount()
    return library.copy(items = library.items.map { it.copy(title = it.name(voiceovers.getValue(it.recap))) })
}

private fun Item.name(voiceovers: Int): String = when {
    recap.isNullOrBlank() -> title
    voiceovers == 1 || recap == title -> recap
    else -> "$recap — $title"
}

fun readScript(raw: String): Script = json.decodeFromString(checked(raw))

fun Script.blockAt(seconds: Double): Int = blocks.indexOfLast { it.start <= seconds }.coerceAtLeast(0)
