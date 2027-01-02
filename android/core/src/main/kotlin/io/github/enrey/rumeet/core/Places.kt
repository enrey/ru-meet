package io.github.enrey.rumeet.core

import kotlinx.serialization.Serializable

@Serializable
data class Place(val block: Int, val offset: Double, val done: Boolean = false, val updatedAt: Long)

@Serializable
data class Places(val version: Int = FORMAT_VERSION, val items: Map<String, Place> = emptyMap())

fun Script.placeAt(seconds: Double, done: Boolean, now: Long): Place {
    val block = blockAt(seconds)
    val offset = (seconds - blocks[block].start).coerceAtLeast(0.0)
    return Place(block, offset, done, now)
}

fun Script.secondsOf(place: Place): Double {
    val block = blocks.getOrNull(place.block) ?: return 0.0
    return (block.start + place.offset).coerceIn(block.start, block.end)
}

fun latest(own: Map<String, Place>, other: Map<String, Place>): Map<String, Place> =
    (own.keys + other.keys).associateWith { id ->
        listOfNotNull(own[id], other[id]).maxBy { it.updatedAt }
    }

fun writePlaces(places: Places): String = json.encodeToString(Places.serializer(), places)

fun readPlaces(raw: String): Places = json.decodeFromString<Places>(raw).also {
    if (it.version > FORMAT_VERSION) throw NewerFormat()
}
