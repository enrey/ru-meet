package io.github.enrey.rumeet.core

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import java.util.concurrent.TimeUnit
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import okhttp3.FormBody
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response

private const val CLIENT_ID = "b6811be777434c8b97240ea69a612790"
private const val OAUTH = "https://oauth.yandex.ru"
private const val API = "https://cloud-api.yandex.net"

class LoginExpired : IOException("The Yandex login has expired")

class WrongCode : IOException("The code did not fit or has expired")

class DiskError(val status: Int) : IOException("Yandex Disk answered with an error $status")

@Serializable
data class Login(@SerialName("access_token") val token: String, @SerialName("expires_in") val expiresIn: Long)

@Serializable
private data class Link(val href: String)

fun newVerifier(): String = ByteArray(48).also(SecureRandom()::nextBytes).encoded()

fun loginUrl(verifier: String): String = "$OAUTH/authorize".toHttpUrl().newBuilder()
    .addQueryParameter("response_type", "code")
    .addQueryParameter("client_id", CLIENT_ID)
    .addQueryParameter("code_challenge", MessageDigest.getInstance("SHA-256").digest(verifier.toByteArray()).encoded())
    .addQueryParameter("code_challenge_method", "S256")
    .build()
    .toString()

private fun ByteArray.encoded(): String = Base64.getUrlEncoder().withoutPadding().encodeToString(this)

class Disk(private val token: String = "", private val oauth: String = OAUTH, private val api: String = API) {
    private val http = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .build()

    fun logIn(code: String, verifier: String): Login {
        val form = FormBody.Builder()
            .add("grant_type", "authorization_code")
            .add("code", code.trim())
            .add("client_id", CLIENT_ID)
            .add("code_verifier", verifier)
            .build()
        return http.newCall(Request.Builder().url("$oauth/token").post(form).build()).execute().use {
            if (it.code == 400) throw WrongCode()
            json.decodeFromString(it.accepted().body.string())
        }
    }

    fun read(path: String): String? {
        val link = link("download", path) ?: return null
        return http.newCall(Request.Builder().url(link).build()).execute().use { it.accepted().body.string() }
    }

    fun write(path: String, content: String) {
        val link = link("upload", path) ?: throw DiskError(404)
        val body = content.toRequestBody("application/json".toMediaType())
        http.newCall(Request.Builder().url(link).put(body).build()).execute().use { it.accepted() }
    }

    fun makeFolder(path: String) {
        val url = "$api/v1/disk/resources".toHttpUrl().newBuilder().addQueryParameter("path", "app:/$path").build()
        val request = Request.Builder().url(url).header("Authorization", "OAuth $token").put(ByteArray(0).toRequestBody())
        http.newCall(request.build()).execute().use { if (it.code != 409) it.accepted() }
    }

    fun download(path: String, to: File, size: Long, progress: (Long) -> Unit = {}) {
        if (to.isFile && to.length() == size) return
        to.parentFile?.mkdirs()
        val part = File(to.path + ".part")
        if (part.length() >= size) part.delete()
        val link = link("download", path) ?: throw DiskError(404)
        val request = Request.Builder().url(link)
        if (part.length() > 0) request.header("Range", "bytes=${part.length()}-")
        http.newCall(request.build()).execute().use { response ->
            response.accepted()
            val resumed = response.code == 206
            var written = if (resumed) part.length() else 0
            FileOutputStream(part, resumed).use { file ->
                val buffer = ByteArray(64 * 1024)
                val input = response.body.byteStream()
                while (true) {
                    val count = input.read(buffer)
                    if (count < 0) break
                    file.write(buffer, 0, count)
                    written += count
                    progress(written)
                }
            }
        }
        if (part.length() != size) {
            val length = part.length()
            if (length > size) part.delete()
            throw IOException("Downloaded $length bytes of $size")
        }
        if (!part.renameTo(to)) throw IOException("Could not save ${to.name}")
    }

    private fun link(action: String, path: String): String? {
        val url = "$api/v1/disk/resources/$action".toHttpUrl().newBuilder().addQueryParameter("path", "app:/$path")
        if (action == "upload") url.addQueryParameter("overwrite", "true")
        val request = Request.Builder().url(url.build()).header("Authorization", "OAuth $token").build()
        return http.newCall(request).execute().use {
            if (it.code == 404) null else json.decodeFromString<Link>(it.accepted().body.string()).href
        }
    }

    private fun Response.accepted(): Response = when {
        isSuccessful -> this
        code == 401 -> throw LoginExpired()
        else -> throw DiskError(code)
    }
}
