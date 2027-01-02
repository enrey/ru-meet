package io.github.enrey.rumeet.core

data class Flash(val block: Int, val text: String, val from: Int, val start: Double, val weight: Double) {
    val to: Int get() = from + text.length

    val pivot: Int
        get() {
            val first = text.indexOfFirst(Char::isLetterOrDigit).coerceAtLeast(0)
            val length = text.indexOfLast(Char::isLetterOrDigit).coerceAtLeast(first) - first + 1
            return first + when {
                length <= 1 -> 0
                length <= 5 -> 1
                length <= 9 -> 2
                length <= 13 -> 3
                else -> 4
            }
        }
}

private val written = Regex("\\S+")

private fun pieces(text: String): List<IntRange> {
    val pieces = mutableListOf<IntRange>()
    var opening: Int? = null
    for (match in written.findAll(text)) {
        val spoken = match.value.any(Char::isLetterOrDigit)
        when {
            spoken -> {
                pieces += (opening ?: match.range.first)..match.range.last
                opening = null
            }
            pieces.isNotEmpty() -> pieces[pieces.lastIndex] = pieces.last().first..match.range.last
            opening == null -> opening = match.range.first
        }
    }
    return pieces
}

private fun Block.starts(pieces: List<IntRange>): List<Double> {
    val known = pieces.map { piece -> words.firstOrNull { it.size == 4 && it[2].toInt() in piece }?.get(0) }
    val starts = DoubleArray(pieces.size)
    var index = 0
    while (index < pieces.size) {
        val next = (index + 1..<pieces.size).firstOrNull { known[it] != null } ?: pieces.size
        val from = known[index] ?: start
        val until = known.getOrNull(next) ?: end
        val letters = (index..<next).sumOf { pieces[it].count() }
        var passed = 0
        for (piece in index..<next) {
            starts[piece] = from + (until - from).coerceAtLeast(0.0) * passed / letters
            passed += pieces[piece].count()
        }
        index = next
    }
    return starts.toList()
}

private fun weight(text: String, last: Boolean): Double {
    val end = text.lastOrNull { it !in "»\")”" }
    val pause = when {
        last -> 1.5
        end != null && end in ".!?…" -> 1.0
        end != null && end in ",;:—–" -> 0.5
        else -> 0.0
    }
    return 1.0 + 0.05 * (text.length - 6).coerceIn(0, 12) + pause
}

fun Script.flashes(): List<Flash> {
    var before = 0.0
    return blocks.flatMapIndexed { number, block ->
        val pieces = pieces(block.text)
        block.starts(pieces).mapIndexed { index, start ->
            before = maxOf(before, start)
            val text = block.text.substring(pieces[index])
            Flash(number, text, pieces[index].first, before, weight(text, index == pieces.lastIndex))
        }
    }
}

fun List<Flash>.at(seconds: Double): Int {
    val found = binarySearch { if (it.start <= seconds) -1 else 1 }
    return (-found - 2).coerceAtLeast(0)
}

fun List<Flash>.beat(wordsPerMinute: Int): Double =
    if (isEmpty()) 0.0 else 60_000.0 / wordsPerMinute / (sumOf { it.weight } / size)
