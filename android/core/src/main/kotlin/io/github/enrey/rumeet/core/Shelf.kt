package io.github.enrey.rumeet.core

import java.io.File

class Shelf(private val root: File) {
    private val list = File(root, "library.json")

    fun library(): Library? = if (list.isFile) runCatching { readLibrary(list.readText()) }.getOrNull() else null

    fun audio(item: Item): File = inside(item.audio)

    fun text(item: Item): File = inside(item.text)

    fun has(item: Item): Boolean = audio(item).length() == item.bytes && text(item).isFile

    fun script(item: Item): Script = readScript(text(item).readText())

    fun refresh(disk: Disk, playing: String? = null): Library {
        val raw = disk.read("library.json") ?: return library() ?: Library()
        val fresh = readLibrary(raw)
        val known = library()
        root.mkdirs()
        save(list, raw)
        val kept = fresh.items.flatMap { listOf(audio(it), text(it)) }.toSet()
        for (gone in known?.items.orEmpty()) {
            if (gone.id == playing) continue
            for (file in listOf(audio(gone), text(gone))) {
                if (file !in kept) {
                    file.delete()
                    File(file.path + ".part").delete()
                }
            }
        }
        return fresh
    }

    fun fetch(disk: Disk, item: Item, progress: (Long) -> Unit = {}) {
        if (!text(item).isFile) {
            val raw = disk.read(item.text) ?: throw DiskError(404)
            readScript(raw)
            text(item).parentFile?.mkdirs()
            save(text(item), raw)
        }
        disk.download(item.audio, audio(item), item.bytes, progress)
    }

    fun drop(item: Item) {
        audio(item).delete()
    }

    fun clear() {
        root.deleteRecursively()
    }

    private fun save(file: File, content: String) {
        val part = File(file.path + ".part")
        part.writeText(content)
        file.delete()
        check(part.renameTo(file)) { "Could not save ${file.name}" }
    }

    private fun inside(path: String): File {
        val file = File(root, path).canonicalFile
        require(file.startsWith(root.canonicalFile)) { "The path leads outside the folder" }
        return file
    }
}
