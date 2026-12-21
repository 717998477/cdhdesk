package app.airhand.android.core

import org.json.JSONObject
import java.io.IOException
import java.net.URI
import java.security.KeyFactory
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import kotlin.io.encoding.Base64

/** 只在编入更新公钥时提供加速。前缀后直接拼完整 GitHub URL，不接受凭据、查询参数、片段或转义。 */
object UpdateProxy {
    const val GH_PROXY = "https://gh-proxy.org/"
    private val pattern = Regex("""https://[A-Za-z0-9.:\[\]-]+(?:/[A-Za-z0-9._~/-]*)?""")

    fun normalize(value: String): String? {
        val raw = value.trim()
        if (raw.isEmpty()) return ""
        if (raw.length > 512 || !pattern.matches(raw)) return null
        val uri = runCatching { URI(raw) }.getOrNull() ?: return null
        if (uri.host.isNullOrEmpty() || uri.rawAuthority.endsWith(':') ||
            (uri.port != -1 && uri.port !in 1..65535) || uri.path.split('/').any { it == ".." || it == "." }
        ) return null
        return (raw.trimEnd('/') + "/").takeIf { it.length <= 512 }
    }
}

internal class InvalidManifest : IOException("missing or invalid signed update manifest")

/** 和桌面版 update/manifest.rs 共用 .github/scripts/sign-update.mjs 签出的清单。 */
internal object UpdateManifest {
    /** 先验证 payload 原始 UTF-8，再读仓库、版本和本平台的文件。绝不沿用镜像返回的 URL、摘要、大小。 */
    fun verify(text: String, key: String, repo: String, candidate: UpdateRelease, proxy: String): UpdateRelease {
        try {
            val envelope = JSONObject(text)
            val payload = envelope.getString("payload")
            val publicKey = KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(Base64.decode(key)))
            val verifier = Signature.getInstance("SHA256withECDSA")
            verifier.initVerify(publicKey)
            verifier.update(payload.toByteArray(Charsets.UTF_8))
            require(verifier.verify(Base64.decode(envelope.getString("signature"))))

            val signed = JSONObject(payload)
            require(signed.getString("format") == "airhand-update-v1" && signed.getString("repo") == repo)
            val version = signed.getString("version")
            require(version == candidate.version && signed.getBoolean("prerelease") == candidate.prerelease)
            val name = "Airhand_${version}_${UpdateCheck.ASSET_SUFFIX}"
            val file = signed.getJSONObject("assets").getJSONObject(name)
            val size = file.getLong("size")
            require(size in 1..Updater.MAX_SIZE)
            val digest = requireNotNull(UpdateCheck.digest("sha256:${file.getString("sha256")}"))
            val releases = "https://github.com/$repo/releases"
            return UpdateRelease(
                version, candidate.prerelease, "$releases/tag/v$version", name,
                "$proxy$releases/download/v$version/$name", size, digest, null,
            )
        } catch (_: Exception) {
            throw InvalidManifest()
        }
    }
}
