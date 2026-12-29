package app.airhand.android.ui

import android.content.Context
import android.text.format.DateUtils
import androidx.annotation.StringRes
import app.airhand.android.R
import app.airhand.android.controller.RemoteCamera
import app.airhand.android.controller.RemoteMic
import app.airhand.android.core.CameraState
import app.airhand.android.core.GamepadSupport
import app.airhand.android.core.MicState
import app.airhand.android.core.Notice
import app.airhand.android.core.OsKind
import app.airhand.android.core.Problem
import app.airhand.android.core.RoutePolicy
import app.airhand.android.core.RouteStats
import app.airhand.android.core.ServerState
import app.airhand.android.core.UpdateProblem
import app.airhand.android.core.UpdateState
import app.airhand.android.core.Updater

/**
 * 把 Rust 传来的类型（Problem / Notice / ServerState）按本机语言变成文字。
 * 和桌面控制台一样：对方和服务器只发类型，界面上不会出现别的设备的语言。
 *
 * 类型 → 文案的对应关系（[problemRes] / [noticeRes]）不依赖 Context，单元测试（MessagesTest）据此检查
 * Rust 的每一种 `Problem` / `NoticeView` 都有文案，两种语言的词条和参数也一致。
 * Rust 端新增变体时要在这里补上，否则测试失败。
 */
object Messages {
    @StringRes
    fun routeName(policy: RoutePolicy): Int = when (policy) {
        RoutePolicy.AUTO -> R.string.route_auto
        RoutePolicy.PREFER_DIRECT -> R.string.route_prefer
        RoutePolicy.RELAY_ONLY -> R.string.route_only
    }

    @StringRes
    fun routeHint(policy: RoutePolicy): Int = when (policy) {
        RoutePolicy.AUTO -> R.string.route_auto_hint
        RoutePolicy.PREFER_DIRECT -> R.string.route_prefer_hint
        RoutePolicy.RELAY_ONLY -> R.string.route_only_hint
    }

    fun routeDetails(ctx: Context, route: RouteStats): String? {
        val reason = when (route.state) {
            "waiting", "punching" -> R.string.route_trying
            "punchFailed" -> R.string.route_punch_failed
            "handshakeFailed" -> R.string.route_handshake_failed
            "relayFaster" -> R.string.route_relay_faster
            "measuring", "standby" -> R.string.route_standby
            "lost" -> R.string.route_lost
            "relayOnly" -> R.string.route_only
            "noAnswer", "unavailable" -> R.string.route_unavailable
            else -> null
        }
        return listOfNotNull(
            reason?.let { ctx.getString(it) },
            route.family?.let { "IPv$it" },
            route.directMs?.let { "${ctx.getString(R.string.path_direct)} %.1f ms".format(it) },
            route.relayMs?.let { "${ctx.getString(R.string.path_relayed)} %.1f ms".format(it) },
        ).joinToString(" · ").ifBlank { null }
    }

    internal fun micHint(ctx: Context, mic: RemoteMic.Status): String {
        val res = when (mic.failure) {
            RemoteMic.Failure.DENIED -> R.string.mic_denied
            RemoteMic.Failure.NO_ENCODER -> R.string.mic_no_encoder
            RemoteMic.Failure.RECORDING -> R.string.mic_record_failed
            RemoteMic.Failure.REMOTE, null -> when (mic.host) {
                MicState.READY -> when {
                    mic.failure != null -> R.string.mic_stopped
                    mic.live -> R.string.mic_live
                    mic.enabled -> R.string.mic_starting
                    else -> R.string.mic_desc
                }
                MicState.PREPARING -> R.string.mic_preparing
                MicState.BUSY -> R.string.mic_busy
                MicState.NO_DRIVER -> R.string.mic_no_driver
                MicState.FAILED, MicState.SETUP_FAILED ->
                    if (mic.detail.isNullOrBlank()) R.string.mic_unavailable else R.string.mic_failed
                MicState.NO_DEVICE, MicState.STEAM_MISSING, MicState.UNSUPPORTED -> R.string.mic_unavailable
            }
        }
        return ctx.getString(res, mic.detail.orEmpty())
    }

    internal fun cameraHint(ctx: Context, cam: RemoteCamera.Status): String {
        val res = when (cam.failure) {
            RemoteCamera.Failure.DENIED -> R.string.camera_denied
            RemoteCamera.Failure.NO_CAMERA -> R.string.camera_no_camera
            RemoteCamera.Failure.RECORDING -> R.string.camera_record_failed
            RemoteCamera.Failure.REMOTE -> when (cam.host) {
                CameraState.BUSY -> R.string.camera_busy
                CameraState.NO_DRIVER -> R.string.camera_no_driver
                CameraState.NO_PERMISSION -> R.string.camera_no_permission
                else -> R.string.camera_stopped
            }
            null -> when (cam.host) {
                CameraState.AVAILABLE -> if (cam.enabled) R.string.camera_starting else R.string.camera_desc
                CameraState.READY -> if (cam.live) R.string.camera_live else R.string.camera_ready
                CameraState.STREAMING -> R.string.camera_live
                CameraState.BUSY -> R.string.camera_busy
                CameraState.NO_DRIVER -> R.string.camera_no_driver
                CameraState.NO_PERMISSION -> R.string.camera_no_permission
                else -> R.string.camera_unavailable
            }
        }
        return ctx.getString(res)
    }

    /** 对方能不能接手柄、为什么不能（和控制台的 gamepadHint 一样）：怎么装驱动、给权限按对方的平台说 */
    fun gamepadHint(ctx: Context, state: GamepadSupport, os: OsKind, detail: String?): String = when (state) {
        GamepadSupport.READY -> ctx.getString(R.string.gamepad_ready)
        GamepadSupport.NO_DRIVER -> ctx.getString(
            if (os == OsKind.LINUX) R.string.gamepad_no_driver_linux else R.string.gamepad_no_driver_windows,
        )
        GamepadSupport.NO_PERMISSION -> ctx.getString(R.string.gamepad_no_permission)
        GamepadSupport.FAILED -> ctx.getString(R.string.gamepad_failed, detail ?: "—")
        GamepadSupport.UNSUPPORTED -> ctx.getString(
            if (os == OsKind.MAC) R.string.gamepad_unsupported_mac else R.string.gamepad_unsupported,
        )
    }

    /**
     * 问题对应的文案。带 `detail` 的问题，文案里用 `%1$s` 显示它（不带的文案会忽略这个参数）。
     * 不认识的类型返回 null（显示成通用的"出错了"）
     */
    @StringRes
    fun problemRes(p: Problem): Int? = when (p.kind) {
        "serverUnreachable" -> R.string.problem_server_unreachable
        "certMismatch" -> R.string.problem_cert_mismatch
        "incompatible" -> if ((p.server ?: 0) > (p.client ?: 0)) R.string.problem_incompatible_update_app
        else R.string.problem_incompatible_update_server
        "serverLost" -> R.string.problem_server_lost
        "notConnected" -> R.string.problem_not_connected
        "invalidCode" -> R.string.problem_invalid_code
        "codeNotFound" -> R.string.problem_code_not_found
        "rateLimited" -> R.string.problem_rate_limited
        "hostBusy" -> R.string.problem_host_busy
        "serverTimeout" -> R.string.problem_server_timeout
        "hostOffline" -> R.string.problem_host_offline
        "hostKeyChanged" -> R.string.problem_host_key_changed
        "pairingRequired" -> R.string.problem_pairing_required
        "pairingFailed" -> R.string.problem_pairing_failed
        "pairingUnavailable" -> R.string.problem_pairing_unavailable
        "peerIncompatible" -> if ((p.peer ?: 0) > (p.ours ?: 0)) R.string.problem_peer_incompatible_update_app
        else R.string.problem_peer_incompatible_update_peer
        // 开远程终端时对方不提供（没有允许，或者对方是手机）
        "terminalUnavailable" -> R.string.problem_terminal_unavailable
        "applicationUnavailable" -> R.string.problem_application_unavailable
        "extensionUnavailable" -> R.string.problem_extension_unavailable
        "deviceActionUnavailable" -> R.string.device_action_unavailable
        "deviceActionFailed" -> R.string.device_action_failed
        "deviceActionUnknown" -> R.string.device_action_unknown
        "hostEnded" -> R.string.problem_host_ended
        "hostUnresponsive" -> R.string.problem_host_unresponsive
        "kicked" -> R.string.problem_kicked
        "codeChanged" -> R.string.problem_code_changed
        "sessionEnded" -> R.string.problem_session_ended
        "noSession" -> R.string.problem_no_session
        "noClipboardText" -> R.string.problem_no_clipboard_text
        "failed" -> R.string.problem_failed
        else -> null
    }

    /** 远程终端开不了的原因（Rust 的 `TermError`，不认识的当作 unavailable），带 `detail` 的用 `%1$s` 显示它 */
    @StringRes
    fun termErrorRes(error: String): Int = when (error) {
        "noUser" -> R.string.terminal_error_no_user
        "tooMany" -> R.string.terminal_error_too_many
        "expired" -> R.string.terminal_error_expired
        "spawnFailed" -> R.string.terminal_error_spawn_failed
        else -> R.string.terminal_error_unavailable
    }

    fun termError(ctx: Context, error: String, detail: String?): String = ctx.getString(termErrorRes(error), detail ?: "—")

    fun problem(ctx: Context, p: Problem): String {
        val res = problemRes(p) ?: return ctx.getString(R.string.problem_failed, p.detail ?: p.kind)
        return ctx.getString(res, p.detail ?: "")
    }

    fun server(ctx: Context, s: ServerState): String = when (s) {
        ServerState.Connecting -> ctx.getString(R.string.server_connecting)
        ServerState.Connected -> ctx.getString(R.string.server_connected)
        is ServerState.Disconnected -> problem(ctx, s.reason)
    }

    /**
     * 被控端提示对应的文案（带 `detail` 的用 `%1$s` 显示它）。`xxxRecovered` 只用来撤下之前的提示，本身不显示，
     * 和不认识的类型一样返回 null
     */
    @StringRes
    fun noticeRes(n: Notice, os: OsKind): Int? = when (n.kind) {
        "noDisplays" -> R.string.notice_no_displays
        "wayland" -> R.string.notice_wayland
        "captureFailed" -> R.string.notice_capture_failed
        "audioFailed" -> R.string.notice_audio_failed
        "missingPermissions" -> when {
            os == OsKind.ANDROID -> R.string.notice_android_no_input
            os == OsKind.LINUX -> if (n.screen) R.string.notice_wayland_waiting else R.string.notice_wayland_input
            n.screen && n.input -> R.string.notice_mac_no_screen_input
            n.input -> R.string.notice_mac_no_input
            else -> R.string.notice_mac_no_screen
        }
        "awdl" -> R.string.notice_mac_awdl
        "windowsToGo" -> R.string.notice_windows_to_go
        else -> null
    }

    /**
     * 只看画面（电视）时要显示的提示：本来就不操作，对方没给操作权限（无障碍服务 / 辅助功能）不用提示；
     * 同时缺屏幕录制权限的只说看不到画面。对方 Mac 走 Wi-Fi、对方电脑被标记成 Windows To Go 的建议也不显示
     *（电视上的提示关不掉，又没法去对方电脑上改）。返回 null 表示不显示
     */
    fun forViewer(n: Notice): Notice? = when {
        n.kind == "awdl" || n.kind == "windowsToGo" -> null
        n.kind != "missingPermissions" -> n
        !n.screen -> null
        else -> n.copy(input = false)
    }

    fun notice(ctx: Context, n: Notice, os: OsKind): String {
        val res = noticeRes(n, os) ?: return n.kind
        return ctx.getString(res, n.detail ?: "")
    }

    /** 为什么没能更新（自动更新，见 core/Update.kt） */
    fun updateProblem(ctx: Context, p: UpdateProblem): String = when (p) {
        is UpdateProblem.Network -> ctx.getString(R.string.update_problem_network, p.detail)
        UpdateProblem.Manifest -> ctx.getString(R.string.update_problem_manifest)
        UpdateProblem.Corrupted -> ctx.getString(R.string.update_problem_corrupted)
        UpdateProblem.Declined -> ctx.getString(R.string.update_problem_declined)
        UpdateProblem.Conflict -> ctx.getString(R.string.update_problem_conflict)
        is UpdateProblem.Install -> ctx.getString(R.string.update_problem_install, p.detail)
    }

    /** 更新现在怎么样了 */
    fun update(ctx: Context, s: UpdateState): String = when (s) {
        UpdateState.Idle -> ctx.getString(R.string.update_idle)
        UpdateState.Checking -> ctx.getString(R.string.update_checking)
        UpdateState.UpToDate -> ctx.getString(R.string.update_up_to_date, Updater.CURRENT.toString())
        is UpdateState.Available -> ctx.getString(
            if (s.release.prerelease) R.string.update_available_pre else R.string.update_available,
            s.release.version,
        )
        is UpdateState.Downloading -> ctx.getString(
            R.string.update_downloading,
            s.release.version,
            if (s.total > 0) (s.received * 100 / s.total).toInt().coerceIn(0, 100) else 0,
        )
        is UpdateState.Installing -> ctx.getString(R.string.update_installing, s.release.version)
        is UpdateState.Failed -> s.release?.let { ctx.getString(R.string.update_failed_install, it.version, updateProblem(ctx, s.problem)) }
            ?: ctx.getString(R.string.update_failed_check, updateProblem(ctx, s.problem))
    }

    /** "3 分钟前" 这样的相对时间 */
    fun ago(ctx: Context, t: Long): String =
        if (t <= 0) "" else DateUtils.getRelativeTimeSpanString(t, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString()

    fun osLabel(ctx: Context, os: String): String = os.ifBlank { ctx.getString(R.string.unknown_device) }
}
