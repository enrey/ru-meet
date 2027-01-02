package io.github.enrey.rumeet.core

import java.io.File
import java.io.IOException
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

private const val SCRIPT = """{"version":1,"blocks":[
{"start":0.0,"end":2.0,"text":"Ёлка, дом","words":[[0.1,0.5,0,4],[0.9,1.4,6,9]]},
{"start":2.5,"end":5.0,"text":"Второй","words":[[2.6,3.0,0,6]]}]}"""

class CoreTest {
    @get:Rule
    val folder = TemporaryFolder()
    private val server = MockWebServer()
    private val files = mutableMapOf<String, ByteArray>()
    private val ranges = mutableListOf<String?>()
    private var resumes = true

    @Before
    fun start() {
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.url.queryParameter("path").orEmpty().removePrefix("app:/")
                val action = request.url.encodedPath
                if (action == "/token") return if (request.body!!.utf8().contains("code=good&")) answer(200, """{"access_token":"t","expires_in":60}""") else answer(400)
                if (action == "/file") {
                    if (request.method == "PUT") {
                        files[path] = request.body!!.toByteArray()
                        return answer(201)
                    }
                    val range = request.headers["Range"]
                    ranges += range
                    val from = if (resumes) range?.removePrefix("bytes=")?.removeSuffix("-")?.toInt() else null
                    return MockResponse.Builder().code(if (from == null) 200 else 206).body(Buffer().write(files.getValue(path).drop(from ?: 0).toByteArray())).build()
                }
                if (request.headers["Authorization"] != "OAuth good") return answer(401)
                if (request.method == "PUT") return answer(409)
                if (action.endsWith("download") && path !in files) return answer(404)
                val href = server.url("/file").newBuilder().addQueryParameter("path", path).build()
                return answer(200, """{"href":"$href"}""")
            }
        }
        server.start()
    }

    @After
    fun stop() = server.close()

    private fun answer(code: Int, body: String = "") = MockResponse.Builder().code(code).body(body).build()

    private fun disk(token: String = "good") = server.url("/").toString().removeSuffix("/").let { Disk(token, it, it) }

    private fun item(id: String, version: String = "a") = Item(id, "Лекция", duration = 5.0, bytes = 6, audio = "audio/Лекция о сне $version.m4a", text = "text/$id-$version.json")

    private fun publish(vararg items: Item) {
        for (item in items) {
            files[item.audio] = "звук".encodeToByteArray().copyOf(6)
            files[item.text] = SCRIPT.encodeToByteArray()
        }
        val list = items.joinToString { """{"id":"${it.id}","title":"${it.title}","duration":5.0,"bytes":6,"audio":"${it.audio}","text":"${it.text}","folderId":null,"later":[1]}""" }
        files["library.json"] = """{"version":1,"folders":[],"items":[$list]}""".encodeToByteArray()
    }

    @Test
    fun `words follow the voice`() {
        val script = readScript(SCRIPT)
        val first = script.blocks[0]
        assertNull(first.wordAt(0.0))
        assertEquals("Ёлка", first.text.substring(first.wordAt(0.7)!!))
        assertEquals("дом", first.text.substring(first.wordAt(1.0)!!))
        assertEquals(listOf(0, 0, 1, 1), listOf(-1.0, 2.2, 2.5, 99.0).map(script::blockAt))
        assertNull(Block(0.0, 1.0, "а", listOf(listOf(0.0, 1.0, 0.0, 5.0))).wordAt(0.5))
    }

    @Test
    fun `a place survives a change of the text before it`() {
        val script = readScript(SCRIPT)
        val place = script.placeAt(3.5, false, 10)
        assertEquals(Place(1, 1.0, false, 10), place)
        val longer = Script(listOf(script.blocks[0].copy(end = 9.0), script.blocks[1].copy(start = 9.5, end = 12.0)))
        assertEquals(10.5, longer.secondsOf(place), 0.001)
        assertEquals(12.0, longer.secondsOf(place.copy(offset = 50.0)), 0.001)
        assertEquals(0.0, longer.secondsOf(place.copy(block = 7)), 0.001)
    }

    @Test
    fun `the later place wins`() {
        val old = Place(0, 1.0, false, 1)
        val new = Place(3, 2.0, true, 2)
        assertEquals(mapOf("a" to new, "b" to old, "c" to new), latest(mapOf("a" to old, "b" to old), mapOf("a" to new, "c" to new)))
        val places = Places(items = mapOf("a" to new))
        assertEquals(places, readPlaces(writePlaces(places)))
    }

    @Test
    fun `a login needs the right code`() {
        assertEquals(Login("t", 60), disk().logIn(" good ", "v"))
        assertThrows(WrongCode::class.java) { disk().logIn("bad", "v") }
        assertThrows(LoginExpired::class.java) { disk("old").read("library.json") }
        val verifier = newVerifier()
        assertTrue(verifier.length in 43..128)
        assertTrue(loginUrl(verifier).contains("code_challenge_method=S256"))
    }

    @Test
    fun `a broken download continues from where it stopped`() {
        publish(item("a"))
        val to = File(folder.root, "sound.m4a")
        for (case in listOf(true, false)) {
            resumes = case
            to.delete()
            File(to.path + ".part").writeBytes(files.getValue(item("a").audio).copyOf(4))
            disk().download(item("a").audio, to, 6)
            assertTrue(files.getValue(item("a").audio).contentEquals(to.readBytes()))
        }
        assertEquals(listOf("bytes=4-", "bytes=4-"), ranges)
        assertThrows(IOException::class.java) { disk().download(item("a").audio, File(folder.root, "other.m4a"), 100) }
        assertFalse(File(folder.root, "other.m4a").exists())
    }

    @Test
    fun `the phone follows the list`() {
        val shelf = Shelf(folder.root)
        assertEquals(Library(), shelf.refresh(disk()))
        val (a, b) = item("a") to item("b", "b")
        publish(a, b)
        for (item in shelf.refresh(disk()).items) shelf.fetch(disk(), item)
        assertTrue(shelf.has(a) && shelf.has(b))
        assertEquals(2, shelf.script(a).blocks.size)
        publish(a)
        shelf.refresh(disk(), playing = "b")
        assertTrue(shelf.has(b))
        publish(item("a", "new"))
        shelf.refresh(disk())
        assertFalse(shelf.has(a))
    }

    @Test
    fun `a bad or newer list deletes nothing`() {
        val shelf = Shelf(folder.root)
        publish(item("a"))
        shelf.refresh(disk())
        shelf.fetch(disk(), item("a"))
        for (bad in listOf("", "{}", """{"version":2,"items":[]}""", """{"version":1,"items":[{"id":"a"}]}""")) {
            files["library.json"] = bad.encodeToByteArray()
            assertThrows(Exception::class.java) { shelf.refresh(disk()) }
            assertTrue(shelf.has(item("a")))
            assertEquals(1, shelf.library()!!.items.size)
        }
        files.remove("library.json")
        assertEquals(1, shelf.refresh(disk()).items.size)
    }

    @Test
    fun `a voiceover is called after its recap`() {
        val items = listOf("Сон" to "Озвучка 1", "Маяки" to "Озвучка 1", "Маяки" to "Короткая", null to "Без пересказа")
        val list = items.mapIndexed { index, (recap, title) ->
            """{"id":"$index","title":"$title","recap":${recap?.let { "\"$it\"" }},"duration":1.0,"bytes":1,"audio":"a","text":"t"}"""
        }
        val names = readLibrary("""{"version":1,"items":$list}""").items.map { it.title }
        assertEquals(listOf("Сон", "Маяки — Озвучка 1", "Маяки — Короткая", "Без пересказа"), names)
    }

    @Test
    fun `every written word gets its moment`() {
        val block = Block(10.0, 20.0, "— Это 25 лет — «да».", listOf(listOf(11.0, 11.5, 2.0, 5.0), listOf(14.0, 15.0, 9.0, 12.0)))
        val flashes = Script(listOf(block, Block(20.0, 22.0, "Конец"))).flashes()
        assertEquals(listOf("— Это", "25", "лет —", "«да».", "Конец"), flashes.map { it.text })
        assertEquals(11.0, flashes[0].start, 0.0)
        assertTrue(flashes[1].start > 11.0 && flashes[1].start < 14.0)
        assertEquals(14.0, flashes[2].start, 0.0)
        assertTrue(flashes[3].start > 14.0 && flashes[3].start < 20.0)
        assertEquals(listOf(0, 0, 0, 1, 2, 4), listOf(0.0, 10.0, 11.0, flashes[1].start, 14.0, 99.0).map(flashes::at))
        flashes.forEach { assertEquals(it.text, listOf(block.text, "Конец")[it.block].substring(it.from, it.to)) }
    }

    @Test
    fun `the red letter moves right in longer words`() {
        val letters = listOf("и", "дом", "«дом»", "слово", "память", "интеллект", "способности", "интеллектуальность")
            .map { Flash(0, it, 0, 0.0, 1.0) }.map { it.text[it.pivot] }
        assertEquals("иоолмтсл".toList(), letters)
    }

    @Test
    fun `silent reading keeps the chosen pace`() {
        val text = "Раз, два три. Четыре пять шестьдесят! ".repeat(50)
        val flashes = Script(listOf(Block(0.0, 100.0, text))).flashes()
        assertEquals(60_000.0, flashes.sumOf { it.weight } * flashes.beat(300) * 300 / flashes.size, 0.01)
        assertTrue(emptyList<Flash>().beat(300) == 0.0 && emptyList<Flash>().at(1.0) == 0)
    }

    @Test
    fun `a file name cannot leave the folder`() {
        assertThrows(IllegalArgumentException::class.java) { Shelf(folder.root).audio(item("a").copy(audio = "../x.m4a")) }
    }

    @Test
    fun `a place is written to the disk`() {
        disk().makeFolder("state")
        disk().write("state/phone.json", writePlaces(Places(items = mapOf("a" to Place(1, 2.0, false, 3)))))
        assertEquals(1, readPlaces(disk().read("state/phone.json")!!).items.getValue("a").block)
    }
}
