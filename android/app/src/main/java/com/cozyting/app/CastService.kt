package com.cozyting.app

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.wifi.WifiManager
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import com.cozyting.app.diag.AppLog
import com.cozyting.app.capture.AndroidPackageIdentityLookup
import com.cozyting.app.capture.AudioCaptureBackend
import com.cozyting.app.capture.AutoSourceSelectionPolicy
import com.cozyting.app.capture.CaptureEngineCapabilities
import com.cozyting.app.capture.CaptureEngineMode
import com.cozyting.app.capture.CaptureFailReason
import com.cozyting.app.capture.CaptureScopeMode
import com.cozyting.app.capture.CaptureTargetResolver
import com.cozyting.app.capture.CaptureTargetResult
import com.cozyting.app.capture.MediaProjectionBackend
import com.cozyting.app.capture.PcmProbe
import com.cozyting.app.capture.PrefsTargetAppStore
import com.cozyting.app.capture.ProjectionSessionPolicy
import com.cozyting.app.capture.TargetAppSelection
import com.cozyting.app.capture.shell.PairingNotificationGuide
import com.cozyting.app.capture.shell.ShellCaptureBackend
import com.cozyting.app.cast.ActiveMediaSessionSelector
import com.cozyting.app.cast.AndroidStreamMusicVolume
import com.cozyting.app.cast.CastNotificationFormatter
import com.cozyting.app.cast.LocalOutputMute
import com.cozyting.app.cast.NowPlayingTracker
import com.cozyting.app.audio.LocalMonitorOutput
import com.cozyting.app.cast.PrefsDiscoveredDeviceStore
import com.cozyting.app.compat.AcceptanceAudioDefaults
import com.cozyting.app.compat.CaptureSelectionLayers
import com.cozyting.app.compat.QuickSettingsTileCompat
import com.cozyting.app.ui.AppLocaleManager
import com.cozyting.app.ui.PrefsCastSettingsStore
import com.cozyting.app.ui.VolumeSafetyGuard
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/**
 * 前台服务：持有 Rust 投送会话（多台同步、暂停恢复、中途加入、心跳断线重连）。
 * - 静音测试源：Rust 内置 AAC 静音帧；
 * - 选定 App：MediaProjection → AudioPlaybackCapture(UID+usage) → AAC → NativeBridge.pushAac。
 *
 * Android 14+：用户授权 → mediaProjection FGS → getMediaProjection；不采集麦克风。
 */
/** 一块待编码 PCM（复用池，避免每帧分配触发 GC）。 */
private class PcmBlock(val data: ByteArray) {
    var len: Int = 0
}

class CastService : Service() {
    companion object {
        const val TAG = "CozyTing"
        /** 单块 PCM：1024 帧 × 2 声道 × 2 字节 = 4096 字节（21.33ms）。 */
        const val PCM_BLOCK_BYTES = 4096
        /** 采集→编码队列深度：24 块 ≈ 512ms 弹性，足够吸收编码抖动而不会积压过头。 */
        const val PCM_QUEUE_BLOCKS = 24
        /** 待收尾音箱 IP 的持久化键（进程被杀后靠它补拆流）。 */
        const val KEY_PENDING_TEARDOWN = "pending_teardown_ips"
        /** 停投送时等 `NativeBridge.stop`（协议 CLOSE + TCP 收尾）的上限。 */
        const val STOP_WAIT_MS = 900L
        /** 按 IP 逐台补 CLOSE 时，主流程等待的上限；超时线程继续跑完。 */
        const val TEARDOWN_WAIT_MS = 900L
        const val ACTION_START = "com.cozyting.app.START"
        const val ACTION_STOP = "com.cozyting.app.STOP"
        const val ACTION_VOLUME = "com.cozyting.app.VOLUME"
        const val ACTION_PAUSE = "com.cozyting.app.PAUSE"
        const val ACTION_RESUME = "com.cozyting.app.RESUME"
        const val ACTION_ADD = "com.cozyting.app.ADD"
        const val ACTION_REMOVE = "com.cozyting.app.REMOVE"
        const val ACTION_SWITCH_SOURCE = "com.cozyting.app.SWITCH_SOURCE"
        const val ACTION_SET_DELAY = "com.cozyting.app.SET_DELAY"
        const val EXTRA_IPS = "ips"
        const val EXTRA_IP = "ip"
        const val EXTRA_SOURCE = "source" // "silent" | "app"
        const val EXTRA_DELAY = "delay_ms"
        const val EXTRA_PREMUTE = "premute"
        const val EXTRA_REF = "ref_function"
        const val EXTRA_AUTH = "auth"
        /** 立体声组声道：`ip:1,ip:2`（1 左 / 2 右），空串或缺失表示不下发。 */
        const val EXTRA_STEREO = "stereo_channels"
        /** 运行期切换手机本机出声（不中断投送）。 */
        const val ACTION_SET_LOCAL_MONITOR = "com.cozyting.app.SET_LOCAL_MONITOR"
        const val EXTRA_LOCAL_MONITOR_MODE = "local_monitor_mode"
        /** 运行期调本机音量（0–100，仅本次有效，不落盘）。 */
        const val ACTION_SET_LOCAL_MONITOR_LEVEL = "com.cozyting.app.SET_LOCAL_MONITOR_LEVEL"
        const val EXTRA_LOCAL_MONITOR_LEVEL = "local_monitor_level"

        /** 手机同步出声是否在跑（供首页设备行显示勾选态）。 */
        @JvmStatic @Volatile var localMonitorActive: Boolean = false
        /** 手机侧实测延迟（ms），-1 表示还没测到。 */
        @JvmStatic @Volatile var localMonitorLatencyMs: Int = -1
        /** 当前对齐目标（音箱侧实测端到端延迟，ms）；-1 表示还没拿到。 */
        @JvmStatic @Volatile var localMonitorTargetMs: Int = -1
        const val EXTRA_PROJ_CODE = "proj_code"
        const val EXTRA_PROJ_DATA = "proj_data"
        const val EXTRA_VOLUME = "volume"
        const val EXTRA_VOLUME_CONFIRMED = "volume_confirmed"
        const val EXTRA_SPEAKER_VOLUMES = "speaker_volumes_json"
        const val EXTRA_SECS = "secs"
        const val EXTRA_TARGET_PACKAGE = "target_package"
        const val EXTRA_TARGET_LABEL = "target_label"
        const val EXTRA_TARGET_CERT = "target_cert"
        const val EXTRA_TARGET_AUTO_DETECTED = "target_auto_detected"
        const val EXTRA_MANUAL_OVERRIDE_BLOCKED_PKG = "manual_override_blocked_pkg"
        const val EXTRA_GRANT_SESSION = "grant_session"
        const val EXTRA_LOCAL_MUTE_POLICY = "local_mute_policy"
        const val EXTRA_CAPTURE_ENGINE = "capture_engine" // "standard" | "wireless_debug"
        const val EXTRA_CAPTURE_SCOPE = "capture_scope" // "single_app" | "global_media"
        private const val CHANNEL = "cast"
        private const val NOTIF_ID = 1
        private const val MAX_RECENT_EVENTS = 80
        private const val MAX_OPS_LOG_BYTES = 64 * 1024L
        private val eventsLock = Any()
        private val recentEvents = ArrayDeque<String>()
        private val activeReceiversLock = Any()
        private val activeReceiverIpsSet = linkedSetOf<String>()

        @Volatile var handle = 0L
        @Volatile var lastStats: String = ""
        /** 实时上行码率（kbps），由各接收端 `bytes_written` 每秒增量做 EMA 平滑得出；空闲为 0。 */
        @Volatile var liveBitrateKbps: Int = 0
        /** 当前会话实际生效的编码码率档位（kbps），供界面展示协议徽标。 */
        @Volatile var configuredBitrateKbps: Int = AacEncoder.DEFAULT_BITRATE_KBPS
        @Volatile var lastEvent: String = "空闲"
        @Volatile var paused = false
        @Volatile var source = "silent"
        @Volatile var activeEngineMode: CaptureEngineMode = CaptureEngineMode.STANDARD
        @Volatile var activeScopeMode: CaptureScopeMode = CaptureScopeMode.SINGLE_APP
        @Volatile var targetPackage: String = ""
        @Volatile var targetLabel: String = ""
        @Volatile var targetAutoDetected: Boolean = false
        @Volatile var targetChangeListener: (() -> Unit)? = null
        @Volatile var lastFailMessage: String = ""
        private val hotSwitchFeedback = AtomicReference("")
        /** 最近一次捕获 PCM 探针摘要（验收变体用于 A/B 量化；静音时不可证明过滤） */
        @Volatile var lastPcmProbe: String = ""
        /** 本机 STREAM_MUSIC 静音状态文案（估计/回退说明，非听感保证）。 */
        @Volatile var localMuteStatusZh: String = "本机出声（未尝试静音）"
        @Volatile var localMuteStatus: LocalOutputMute.Status = LocalOutputMute.Status.IDLE
        @Volatile var localMuteStatusResId: Int = R.string.cast_mute_status_idle
        val running = AtomicBoolean(false)

        fun localizedLocalMuteStatus(context: Context): String {
            val res = localMuteStatusResId
            return if (res != 0) context.getString(res) else localMuteStatusZh
        }

        /** 一次性读取并清空最近一次投送中热切音源反馈（成功或失败回滚原音源）。 */
        fun consumeHotSwitchFeedback(): String? =
            hotSwitchFeedback.getAndSet("").takeIf { it.isNotBlank() }

        fun autoDelayMs(ctx: Context): Int {
            val wm = ctx.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            @Suppress("DEPRECATION") val f = runCatching { wm.connectionInfo.frequency }.getOrDefault(0)
            return try {
                NativeBridge.delayForFrequency(f)
            } catch (_: LinkageError) {
                // 仅在桌面 JVM 预览单测（无 arm64 JNI .so）时回退，与 L1 delay_for_frequency 一致
                if (f >= 4900) 800 else 1000
            }
        }

        fun parseIps(raw: String): List<String> =
            raw.split(',').map { it.trim() }.filter { it.isNotEmpty() }.distinct()

        fun mergeConnectingReceivers(statsJson: String, connectingIps: Set<String>): String {
            val clean = connectingIps.map { it.trim() }.filter { it.isNotEmpty() }
            if (clean.isEmpty()) return statsJson
            val root = runCatching {
                if (statsJson.isBlank()) JSONObject() else JSONObject(statsJson)
            }.getOrElse { JSONObject() }
            val rs = root.optJSONArray("receivers") ?: JSONArray().also { root.put("receivers", it) }
            val seen = HashSet<String>()
            for (i in 0 until rs.length()) {
                rs.optJSONObject(i)?.optString("ip")?.takeIf { it.isNotBlank() }?.let(seen::add)
            }
            for (ip in clean) {
                if (seen.add(ip)) {
                    rs.put(
                        JSONObject()
                            .put("ip", ip)
                            .put("phase", "connecting")
                            .put("latency_e2e_est_ms", JSONObject.NULL)
                            .put("error", JSONObject.NULL),
                    )
                }
            }
            return root.toString()
        }

        fun removeReceiverFromStatsJson(statsJson: String, ip: String): String {
            val target = ip.trim()
            if (statsJson.isBlank() || target.isEmpty()) return statsJson
            val root = runCatching { JSONObject(statsJson) }.getOrNull() ?: return statsJson
            val rs = root.optJSONArray("receivers") ?: return statsJson
            val filtered = JSONArray()
            for (i in 0 until rs.length()) {
                val item = rs.optJSONObject(i) ?: continue
                if (item.optString("ip") != target) {
                    filtered.put(item)
                }
            }
            root.put("receivers", filtered)
            return root.toString()
        }

        fun primeConnectingReceivers(ips: Collection<String>) {
            val clean = ips.map { it.trim() }.filter { it.isNotEmpty() }.toSet()
            if (clean.isEmpty()) return
            addActiveReceiverIps(clean)
            lastStats = mergeConnectingReceivers(lastStats, clean)
        }

        fun primeRemovingReceiver(ip: String) {
            val target = ip.trim()
            if (target.isEmpty()) return
            removeActiveReceiverIp(target)
            lastStats = removeReceiverFromStatsJson(lastStats, target)
        }

        fun extractReceiverIpsFromStats(statsJson: String): Set<String> {
            if (statsJson.isBlank()) return emptySet()
            return runCatching {
                val root = JSONObject(statsJson)
                val rs = root.optJSONArray("receivers") ?: return@runCatching emptySet<String>()
                val out = linkedSetOf<String>()
                for (i in 0 until rs.length()) {
                    rs.optJSONObject(i)?.optString("ip")?.trim()?.takeIf { it.isNotEmpty() }?.let(out::add)
                }
                out
            }.getOrDefault(emptySet())
        }

        /**
         * 返回当前活跃投送会话的接收端 IP 集合（`CastService` 单一事实来源）：
         * 仅在 `running == true` 时非空，优先取 L1 `lastStats.receivers`，空时回退内存活跃集合。
         */
        fun activeReceiverIps(): Set<String> {
            if (!running.get()) return emptySet()
            val fromStats = extractReceiverIpsFromStats(lastStats)
            if (fromStats.isNotEmpty()) return fromStats
            return synchronized(activeReceiversLock) { activeReceiverIpsSet.toSet() }
        }

        internal fun setActiveReceiverIps(ips: Collection<String>) {
            val clean = ips.map { it.trim() }.filter { it.isNotEmpty() }
            synchronized(activeReceiversLock) {
                activeReceiverIpsSet.clear()
                activeReceiverIpsSet.addAll(clean)
            }
        }

        internal fun addActiveReceiverIps(ips: Collection<String>) {
            val clean = ips.map { it.trim() }.filter { it.isNotEmpty() }
            if (clean.isEmpty()) return
            synchronized(activeReceiversLock) {
                activeReceiverIpsSet.addAll(clean)
            }
        }

        internal fun removeActiveReceiverIp(ip: String) {
            val target = ip.trim()
            if (target.isEmpty()) return
            synchronized(activeReceiversLock) {
                activeReceiverIpsSet.remove(target)
            }
        }

        internal fun clearActiveReceiverIps() {
            synchronized(activeReceiversLock) {
                activeReceiverIpsSet.clear()
            }
        }

        fun recordOperationEvent(line: String, opsFile: File? = null): String {
            val ts = SimpleDateFormat("HH:mm:ss.SSS", Locale.US).format(Date())
            val entry = "$ts $line"
            synchronized(eventsLock) {
                while (recentEvents.size >= MAX_RECENT_EVENTS) {
                    recentEvents.removeFirst()
                }
                recentEvents.addLast(entry)
                if (opsFile != null) {
                    runCatching {
                        if (opsFile.exists() && opsFile.length() >= MAX_OPS_LOG_BYTES) {
                            val rotated = File(opsFile.parentFile, "${opsFile.name}.1")
                            opsFile.copyTo(rotated, overwrite = true)
                            opsFile.writeText("")
                        }
                        opsFile.appendText("$entry\n")
                    }
                }
            }
            return entry
        }

        fun recentEventsSnapshot(): List<String> = synchronized(eventsLock) { recentEvents.toList() }

        fun clearRecentEventsForTest() = synchronized(eventsLock) { recentEvents.clear() }
    }

    private var projection: MediaProjection? = null
    private var captureBackend: AudioCaptureBackend? = null
    private var encoder: AacEncoder? = null
    /** 手机本机同步出声（全轨 / 2.1 低频单元），旁路采集 PCM，不依赖 native 层。 */
    private var localMonitor: LocalMonitorOutput? = null
    /** 本次投送实际使用的起播延迟（手机本机出声做垫片对齐要用同一个值）。 */
    @Volatile private var activeDelayMs: Int = 0
    /** 本次会话的本机出声电平（0–100，只在本会话生效，不写偏好）。 */
    @Volatile private var sessionLocalMonitorLevel: Int = -1
    /** 最近一帧真实采集 PCM 的时刻（补静音看门狗用）。 */
    @Volatile private var lastPcmAtMs: Long = 0L
    /** 累计补静音的毫秒数（诊断用）。 */
    @Volatile private var silenceFilledMs: Long = 0L
    /** 开本机出声前的系统媒体音量，停止时原样恢复（"只本次有效"）。 */
    private var musicVolBeforeMonitor = -1
    private var musicMutedBeforeMonitor = false
    /** 采集线程 id：给它抬到 URGENT_AUDIO，减少刷抖音时的抽取抖动。 */
    @Volatile private var audioThreadId = -1L
    /** 最近一次对齐用的音箱实测延迟（ms），变化超过 15ms 才下发新目标。 */
    @Volatile private var lastSpeakerLatencyMs = -1
    /** 开启手机输出前系统的媒体音量索引（-1 表示未接管）。 */
    private var monitorOrigVolumeIndex: Int = -1
    private var monitorOrigMuted: Boolean = false
    @Volatile private var monitorPct: Int = 60
    private val captureLock = Any()
    private val pcmBlocks = AtomicInteger(0)
    private var pcmPeak = 0
    @Volatile private var activeMuteHandling: AudioCaptureBackend.LocalMuteHandling =
        AudioCaptureBackend.LocalMuteHandling.MANAGED_BY_GLOBAL_STREAM_MUTE
    /**
     * 采集 → 编码解耦队列。
     *
     * 采集线程（AudioRecord.read）只做一次 4KB 拷贝入队就返回，**绝不在采集线程里等编码器**；
     * 编码、本机出声旁路、探针统计全部搬到独立线程消费。这样编码器偶发变慢（GC、热降频、
     * MediaCodec 内部抖动）不会再让采集线程阻塞、把 85ms 的 AudioRecord 环缓顶溢出，
     * 也就不会出现「播几首歌后开始一段段卡顿」。
     */
    private val pcmQueue = ArrayBlockingQueue<PcmBlock>(PCM_QUEUE_BLOCKS)
    private val pcmPool = ConcurrentLinkedQueue<PcmBlock>()
    @Volatile private var pcmEncoderThread: Thread? = null
    @Volatile private var pcmEncoderRunning = false
    @Volatile private var pcmQueueDropped = 0L
    @Volatile private var pcmQueuePeakDepth = 0
    @Volatile private var activeKeepLocalOutput: Boolean = false
    private val switchExecutor = Executors.newSingleThreadExecutor { r -> Thread(r, "capture-switch") }
    private var sessionTracker: NowPlayingTracker? = null
    private var blockedUntilNewPlaySeq: Map<String, Long> = emptyMap()
    private var initialBlockedPackage: String? = null
    private var initialSessionsSnapshotted = false
    @Volatile private var switchingToPackage: String? = null
    private val main = Handler(Looper.getMainLooper())
    private var wifiLock: WifiManager.WifiLock? = null
    private var wakeLock: PowerManager.WakeLock? = null
    @Volatile private var pushed = 0L
    @Volatile private var dropped = 0L
    private var projectionType = false
    private var activeGrantSession: String? = null
    private var captureUid: Int = -1
    private val sessionPolicy = ProjectionSessionPolicy()
    private var noAudioHintPosted = false
    /**
     * 禁止在属性初始化器里 `AndroidStreamMusicVolume(this)`：Service 构造时 base context
     * 尚未 attach，getApplicationContext() 会 NPE（真机 0.9.1 已复现）。
     * 仅在 [onCreate] 之后赋值。
     */
    private lateinit var localMute: LocalOutputMute
    private lateinit var settingsStore: PrefsCastSettingsStore
    private lateinit var targetStore: PrefsTargetAppStore
    private lateinit var deviceStore: PrefsDiscoveredDeviceStore
    @Volatile private var activeInitialIps: List<String> = emptyList()
    @Volatile private var lastNotificationSignature: String = ""

    override fun onCreate() {
        super.onCreate()
        AppLog.init(applicationContext)
        settingsStore = PrefsCastSettingsStore(applicationContext)
        targetStore = PrefsTargetAppStore(applicationContext)
        deviceStore = PrefsDiscoveredDeviceStore(applicationContext)
        localMute = LocalOutputMute(
            AndroidStreamMusicVolume.fromAttachedContext(applicationContext),
            restoreVolumeIndex = AcceptanceAudioDefaults.restoreLocalVolumeIndex(BuildConfig.IS_ACCEPTANCE),
        )
        // 上次投送没干净收尾（崩溃 / 被系统杀掉 / 连接失败）→ 启动时补一次 CLOSE。
        // 音箱侧挂着 mirroring 会话时，手机自带的 MiPlay 投送列表里是搜不到它的。
        val stale = runCatching { teardownPrefs().getString(KEY_PENDING_TEARDOWN, "").orEmpty() }.getOrDefault("")
        if (stale.isNotBlank()) {
            AppLog.i(TAG, "检测到上次未收尾的音箱: $stale → 启动补拆流")
            main.post {
                if (running.get()) {
                    AppLog.i(TAG, "已在投送中，跳过启动补拆流（交给 stopCast 处理）")
                } else {
                    teardownSpeakers(parseIps(stale), 0L)
                }
            }
        }
    }

    // ---------------------------------------------------------------- 拆流收尾 -

    private fun teardownPrefs() =
        applicationContext.getSharedPreferences("cast_teardown", Context.MODE_PRIVATE)

    /** 记录「可能还挂着会话」的音箱 IP，进程被杀后下次启动可兜底补 CLOSE。 */
    private fun rememberCastingIps(ips: Collection<String>) {
        val clean = ips.map { it.trim() }.filter { it.isNotEmpty() }
        if (clean.isEmpty()) return
        runCatching {
            val p = teardownPrefs()
            val cur = parseIps(p.getString(KEY_PENDING_TEARDOWN, "").orEmpty())
            p.edit().putString(KEY_PENDING_TEARDOWN, (cur + clean).distinct().joinToString(",")).apply()
        }
    }

    private fun putRememberedIps(ips: Collection<String>) {
        runCatching {
            val clean = ips.map { it.trim() }.filter { it.isNotEmpty() }.distinct()
            val e = teardownPrefs().edit()
            if (clean.isEmpty()) e.remove(KEY_PENDING_TEARDOWN) else e.putString(KEY_PENDING_TEARDOWN, clean.joinToString(","))
            e.apply()
        }
    }

    /**
     * 逐台给音箱下发拆流（新建控制连接 + CLOSE，不 OPEN、不重开会话）。
     *
     * 为什么必须单独做一遍：`NativeBridge.stop` 只能拆「本进程还活着的句柄」，
     * 崩溃/被杀/握手失败时根本没有句柄，音箱就一直停在 mirroring 态。
     * 这里最多等 [waitMs]，超时也让线程自己跑完（非 daemon），绝不 fire-and-forget。
     */
    private fun teardownSpeakers(ips: Collection<String>, waitMs: Long) {
        val clean = ips.map { it.trim() }.filter { it.isNotEmpty() }.distinct()
        if (clean.isEmpty()) return
        val latch = CountDownLatch(1)
        Thread({
            var okList = emptyList<String>()
            var failList = emptyList<String>()
            runCatching {
                val r = NativeBridge.teardown(clean.joinToString(","))
                AppLog.i(TAG, "teardown ${clean.joinToString(",")} → $r")
                okList = r.substringAfter("ok=", "").substringBefore('\t')
                    .split(',').map { it.trim() }.filter { it.isNotEmpty() }
                failList = r.substringAfter("fail=", "").split(',')
                    .map { it.trim().substringBefore(':') }.filter { it.isNotEmpty() }
                failList.forEach { AppLog.w(TAG, "teardown 未确认: $it") }
            }.onFailure { AppLog.w(TAG, "teardown 异常: ${it.message}") }
            // 成功的不再留记录；失败的留着，下次启动再补（_ 兜住全部失败的情况）
            val remain = if (okList.isEmpty() && failList.isEmpty()) clean else failList
            putRememberedIps(remain)
            latch.countDown()
        }, "speaker-teardown").apply {
            priority = Thread.MAX_PRIORITY
            isDaemon = false
            start()
        }
        runCatching { latch.await(waitMs, TimeUnit.MILLISECONDS) }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun publishMute(snap: LocalOutputMute.Snapshot) {
        localMuteStatus = snap.status
        localMuteStatusZh = snap.messageZh
        AppLog.i(
            TAG,
            "LOCAL_MUTE status=${snap.status} isStreamMute=${snap.streamMuted} " +
                "probeLocked=${snap.probeLocked} policy=${snap.policy} api=${snap.api} msg=${snap.messageZh}",
        )
    }

    private fun event(s: String) {
        lastEvent = s.substringBefore('{').trim().trimEnd('：', ':').take(80).ifEmpty { s.take(80) }
        val opsFile = runCatching { applicationContext?.filesDir?.let { File(it, "cast_ops.log") } }.getOrNull()
        val stamped = recordOperationEvent(s, opsFile)
        AppLog.i(TAG, "OP_EVENT $stamped")
    }

    private fun bg(name: String, f: () -> Unit) = Thread(f, name).start()

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // 系统因 START_STICKY 重启我们时会带 null intent：没有指令就安静退出，避免幽灵服务
        if (intent?.action == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        val h = handle
        when (intent?.action) {
            ACTION_STOP -> { stopCast(); stopSelf(); return START_NOT_STICKY }
            ACTION_VOLUME -> {
                val v = intent.getIntExtra(EXTRA_VOLUME, 0).coerceIn(0, 100)
                val confirmed = intent.getBooleanExtra(EXTRA_VOLUME_CONFIRMED, false)
                val ip = intent.getStringExtra(EXTRA_IP).orEmpty().trim()
                if (h != 0L && running.get()) {
                    VolumeSafetyGuard.syncToNative(settingsStore.volumeGuardPolicy())
                    val res = NativeBridge.queueSetVolumeChecked(h, ip, v, confirmed)
                    event("协调音量(${ip.ifEmpty { "全组" }}, $v, confirmed=$confirmed): $res")
                    QuickSettingsTileCompat.requestListeningState(this)
                }
                return START_NOT_STICKY
            }
            ACTION_SET_LOCAL_MONITOR -> {
                val mode = intent?.getIntExtra(EXTRA_LOCAL_MONITOR_MODE, settingsStore.localMonitorMode)
                    ?: settingsStore.localMonitorMode
                settingsStore.localMonitorMode = mode
                val h = handle
                if (h != 0L && running.get()) {
                    stopLocalMonitor()
                    if (mode != PrefsCastSettingsStore.LOCAL_MONITOR_OFF) {
                        startLocalMonitorIfEnabled(activeDelayMs)
                        event("手机同步出声已热切换（投送未中断）")
                    } else {
                        event("手机同步出声已关闭（投送未中断）")
                    }
                }
                return START_NOT_STICKY
            }
            ACTION_SET_LOCAL_MONITOR_LEVEL -> {
                val lv = intent?.getIntExtra(EXTRA_LOCAL_MONITOR_LEVEL, sessionLocalMonitorLevel)
                    ?: sessionLocalMonitorLevel
                sessionLocalMonitorLevel = lv.coerceIn(0, 100)
                if (localMonitorActive) applyMonitorStreamVolume(sessionLocalMonitorLevel)
                return START_NOT_STICKY
            }
            ACTION_PAUSE -> { bg("pause") { paused = true; runCatching { localMonitor?.pause() }; event("暂停: " + NativeBridge.pause(h)); updateNotification(); QuickSettingsTileCompat.requestListeningState(this) }; return START_NOT_STICKY }
            ACTION_RESUME -> { bg("resume") { event("恢复: " + NativeBridge.resume(h)); paused = false; runCatching { localMonitor?.resume() }; updateNotification(); QuickSettingsTileCompat.requestListeningState(this) }; return START_NOT_STICKY }
            ACTION_ADD -> {
                val ip = intent.getStringExtra(EXTRA_IP).orEmpty().trim()
                val reqVol = intent.getIntExtra(EXTRA_VOLUME, -1)
                val confirmed = intent.getBooleanExtra(EXTRA_VOLUME_CONFIRMED, false)
                if (ip.isNotEmpty() && running.get() && h != 0L) {
                    addActiveReceiverIps(listOf(ip))
                    rememberCastingIps(listOf(ip))
                    activeInitialIps = activeReceiverIps().toList()
                    val res = NativeBridge.queueAddReceiver(h, ip)
                    if (reqVol in 0..100) {
                        VolumeSafetyGuard.syncToNative(settingsStore.volumeGuardPolicy())
                        NativeBridge.queueSetVolumeChecked(h, ip, reqVol, confirmed)
                    }
                    lastStats = NativeBridge.stats(h)
                    event("协调加入 $ip: $res")
                    updateNotification(force = true)
                    QuickSettingsTileCompat.requestListeningState(this)
                }
                return START_NOT_STICKY
            }
            ACTION_REMOVE -> {
                val ip = intent.getStringExtra(EXTRA_IP).orEmpty().trim()
                if (ip.isNotEmpty() && h != 0L) {
                    removeActiveReceiverIp(ip)
                    activeInitialIps = activeReceiverIps().toList()
                    NativeBridge.queueRemoveReceiver(h, ip)
                    lastStats = NativeBridge.stats(h)
                    event("协调移除 $ip")
                    updateNotification(force = true)
                    QuickSettingsTileCompat.requestListeningState(this)
                }
                return START_NOT_STICKY
            }
            ACTION_SWITCH_SOURCE -> {
                val pkg = intent.getStringExtra(EXTRA_TARGET_PACKAGE).orEmpty().trim()
                val label = intent.getStringExtra(EXTRA_TARGET_LABEL).orEmpty().trim()
                val blocked = intent.getStringExtra(EXTRA_MANUAL_OVERRIDE_BLOCKED_PKG)?.trim()
                    ?.takeIf { it.isNotEmpty() }
                if (running.get() && source == "app" && pkg.isNotEmpty()) {
                    if (blocked != null) {
                        val currentSnaps = sessionTracker?.currentSessionsSnapshot().orEmpty()
                        val blockedSeq = currentSnaps
                            .filter { it.packageName == blocked && it.isPlaying }
                            .maxOfOrNull { it.lastBecamePlayingSeq }
                            ?: Long.MAX_VALUE
                        blockedUntilNewPlaySeq = blockedUntilNewPlaySeq + (blocked to blockedSeq)
                    }
                    if (pkg != targetPackage && pkg != switchingToPackage) {
                        requestHotSwitchTarget(pkg, label.ifEmpty { resolveAppLabel(pkg) }, autoDetected = false)
                    }
                }
                return START_NOT_STICKY
            }
            ACTION_SET_DELAY -> {
                val reqDelay = intent.getIntExtra(EXTRA_DELAY, 0)
                val effectiveMs = if (reqDelay > 0) reqDelay else autoDelayMs(this)
                if (h != 0L && running.get()) {
                    bg("set-delay") {
                        val res = NativeBridge.setPlaybackDelay(h, effectiveMs)
                        if (handle == h && running.get()) {
                            lastStats = NativeBridge.stats(h)
                            event("热更新播放缓冲延迟(${effectiveMs}ms): $res")
                            main.post { updateNotification() }
                        }
                    }
                }
                return START_NOT_STICKY
            }
        }

        source = intent?.getStringExtra(EXTRA_SOURCE) ?: "silent"
        val requestedEngine = CaptureEngineMode.fromId(
            intent?.getStringExtra(EXTRA_CAPTURE_ENGINE) ?: settingsStore.captureEngineMode.id,
        )
        val requestedScope = CaptureScopeMode.fromId(
            intent?.getStringExtra(EXTRA_CAPTURE_SCOPE) ?: settingsStore.captureScopeMode.id,
        )
        val policyArgEarly = intent?.getStringExtra(EXTRA_LOCAL_MUTE_POLICY).orEmpty()
        activeKeepLocalOutput = policyArgEarly == "keep_local"
        activeEngineMode = if (source == "app") requestedEngine else CaptureEngineMode.STANDARD
        activeScopeMode = if (source == "app" && activeEngineMode == CaptureEngineMode.WIRELESS_DEBUG) {
            requestedScope
        } else {
            CaptureScopeMode.SINGLE_APP
        }
        val ips = intent?.getStringExtra(EXTRA_IPS).orEmpty()
        val initialIps = parseIps(ips)
        if (!running.get()) {
            activeInitialIps = initialIps
            setActiveReceiverIps(initialIps)
            // 先落盘再建连：这一路要是崩在握手里，下次启动才知道该拆哪台
            rememberCastingIps(initialIps)
            if (source == "app" && activeScopeMode == CaptureScopeMode.SINGLE_APP) {
                val earlyPkg = intent?.getStringExtra(EXTRA_TARGET_PACKAGE).orEmpty().trim()
                val earlyLabel = intent?.getStringExtra(EXTRA_TARGET_LABEL).orEmpty().trim()
                if (earlyPkg.isNotEmpty()) targetPackage = earlyPkg
                if (earlyLabel.isNotEmpty()) targetLabel = earlyLabel
            }
        }
        // 无感模式无需 mediaProjection 前台类型，彻底避免「正在投屏」系统状态栏提示
        projectionType = source == "app" && activeEngineMode == CaptureEngineMode.STANDARD

        // Android 14+：先进入对应类型的 FGS，再 getMediaProjection（无感模式仅用 mediaPlayback）
        startForegroundCompat()

        if (running.getAndSet(true)) {
            if (initialIps.isNotEmpty() && h != 0L) {
                addActiveReceiverIps(initialIps)
                activeInitialIps = activeReceiverIps().toList()
                initialIps.forEach { ip -> NativeBridge.queueAddReceiver(h, ip) }
                lastStats = NativeBridge.stats(h)
                event("已在投送中，合并目标音箱: ${initialIps.joinToString(",")}")
                updateNotification(force = true)
            } else {
                event("已在投送中，忽略重复开始")
            }
            return START_NOT_STICKY
        }
        paused = false
        lastFailMessage = ""
        noAudioHintPosted = false
        lastStats = mergeConnectingReceivers("", initialIps.toSet())
        updateNotification(force = true)
        acquireLocks()

        if (source == "app") {
            if (activeEngineMode == CaptureEngineMode.WIRELESS_DEBUG) {
                val caps = CaptureEngineCapabilities.forSdkInt(Build.VERSION.SDK_INT)
                val validation = caps.validate(
                    requestedEngine = activeEngineMode,
                    requestedScope = activeScopeMode,
                    hasPairedCertificate = PairingNotificationGuide.keyStore(this).isPaired(),
                    keepLocalOutput = activeKeepLocalOutput,
                )
                if (validation is CaptureEngineCapabilities.ValidationResult.Rejected) {
                    lastFailMessage = validation.messageZh
                    event("无感采集前置校验拒绝：${validation.messageZh}")
                    abortEarlyStart()
                    return START_NOT_STICKY
                }
            }

            if (activeScopeMode == CaptureScopeMode.SINGLE_APP) {
                val pkg = intent?.getStringExtra(EXTRA_TARGET_PACKAGE).orEmpty()
                val cert = intent?.getStringExtra(EXTRA_TARGET_CERT).orEmpty()
                val resolved = resolveTargetOrFail(pkg, cert)
                if (resolved == null) {
                    abortEarlyStart()
                    return START_NOT_STICKY
                }
                targetPackage = resolved.packageName
                targetLabel = intent?.getStringExtra(EXTRA_TARGET_LABEL)?.takeIf { it.isNotBlank() }
                    ?: resolveAppLabel(resolved.packageName)
                targetAutoDetected = intent?.getBooleanExtra(EXTRA_TARGET_AUTO_DETECTED, false) ?: false
                initialBlockedPackage = intent?.getStringExtra(EXTRA_MANUAL_OVERRIDE_BLOCKED_PKG)?.trim()
                    ?.takeIf { it.isNotEmpty() && it != resolved.packageName }
                captureUid = resolved.uid
                event(CaptureSelectionLayers.statusLine(targetPackage, captureUid))
            } else {
                targetPackage = ""
                targetLabel = AppLocaleManager.localizedContext(this).getString(R.string.cast_notif_global_media)
                targetAutoDetected = false
                initialBlockedPackage = null
                captureUid = -1
                event("已显式启用无感全局媒体捕获模式")
            }

            if (activeEngineMode == CaptureEngineMode.STANDARD) {
                val code = intent!!.getIntExtra(EXTRA_PROJ_CODE, 0)
                val data: Intent? = if (Build.VERSION.SDK_INT >= 33) {
                    intent.getParcelableExtra(EXTRA_PROJ_DATA, Intent::class.java)
                } else {
                    @Suppress("DEPRECATION") intent.getParcelableExtra(EXTRA_PROJ_DATA)
                }
                val grantSession = intent.getStringExtra(EXTRA_GRANT_SESSION) ?: UUID.randomUUID().toString()
                val decision = sessionPolicy.beginAfterUserGrant(grantSession, code)
                if (decision !is ProjectionSessionPolicy.Decision.ProceedToFgsThenGetProjection ||
                    code != Activity.RESULT_OK || data == null
                ) {
                    event("缺少或无效的 MediaProjection 授权（每次会话需重新授权）")
                    lastFailMessage = AppLocaleManager.localizedContext(this).getString(R.string.cast_err_projection_invalid)
                    abortEarlyStart()
                    return START_NOT_STICKY
                }
                activeGrantSession = grantSession
                // FGS 已启动 → 现在才 getMediaProjection
                projection = getSystemService(MediaProjectionManager::class.java).getMediaProjection(code, data)
                if (projection == null) {
                    event("getMediaProjection 返回 null")
                    lastFailMessage = AppLocaleManager.localizedContext(this).getString(R.string.cast_err_projection_null)
                    abortEarlyStart()
                    return START_NOT_STICKY
                }
                projection?.registerCallback(object : MediaProjection.Callback() {
                    override fun onStop() {
                        event("MediaProjection 已停止/撤销，正在清理")
                        lastFailMessage = AppLocaleManager.localizedContext(this@CastService).getString(R.string.cast_err_projection_revoked)
                        stopCast()
                        stopSelf()
                    }
                }, main)
            }
        }

        val reqDelay = intent?.getIntExtra(EXTRA_DELAY, 0) ?: 0
        val delay = if (reqDelay > 0) reqDelay else autoDelayMs(this)
        activeDelayMs = delay
        val premute = intent?.getIntExtra(EXTRA_PREMUTE, 0) ?: 0
        val volumeConfirmed = intent?.getBooleanExtra(EXTRA_VOLUME_CONFIRMED, false) ?: false
        val speakerVolumesMap = linkedMapOf<String, Int>()
        intent?.getStringExtra(EXTRA_SPEAKER_VOLUMES)?.takeIf { it.isNotBlank() }?.let { rawJson ->
            runCatching {
                val obj = JSONObject(rawJson)
                val keys = obj.keys()
                while (keys.hasNext()) {
                    val key = keys.next().trim()
                    val v = obj.optInt(key, -1)
                    if (key.isNotEmpty() && v in 0..100) {
                        speakerVolumesMap[key] = v
                    }
                }
            }
        }
        val ref = intent?.getStringExtra(EXTRA_REF).orEmpty()
        val secs = intent?.getIntExtra(EXTRA_SECS, 0) ?: 0
        val sessionHandle = NativeBridge.create(source == "silent")
        handle = sessionHandle
        bg("cast-start") {
            val srcLabel = if (source == "app") "app=$targetPackage uid=$captureUid" else "silent"
            event("连接音箱 $ips（source=$srcLabel, delay=${delay}ms${if (reqDelay <= 0) "(自动)" else ""}, 音量=$premute）")
            val authReq = intent?.getIntExtra(EXTRA_AUTH, 0) ?: 0
            event("auth_mode_requested=$authReq (${AuthModeResolve.label(authReq)})")
            NativeBridge.setAuthMode(authReq)
            VolumeSafetyGuard.syncToNative(settingsStore.volumeGuardPolicy())
            val stereoSpec = intent?.getStringExtra(EXTRA_STEREO).orEmpty()
            if (stereoSpec.isNotBlank()) {
                val n = NativeBridge.setStereoChannels(sessionHandle, stereoSpec)
                event("立体声组声道下发：$stereoSpec（命中 $n 台）")
            }
            val tConnectStart = SystemClock.elapsedRealtime()
            val connectJson: () -> String = {
                NativeBridge.connectWithVolumeConfirm(
                    sessionHandle,
                    ips,
                    delay,
                    premute,
                    premute,
                    ref,
                    Build.MODEL ?: "Android",
                    volumeConfirmed,
                )
            }
            var captureStartMs = 0L
            val st: String
            if (source == "app") {
                // 采集初始化（MediaProjection / 无感 Helper 建立）与 8899 握手互不依赖，
                // 并行跑可避免两段时间串行相加——这是「要等十几秒才连上」的主要成因之一。
                val fut = CompletableFuture<String>()
                val connectThread = Thread({
                    try {
                        fut.complete(connectJson())
                    } catch (t: Throwable) {
                        fut.completeExceptionally(t)
                    }
                }, "cast-connect")
                connectThread.isDaemon = true
                connectThread.start()
                val tCaptureStart = SystemClock.elapsedRealtime()
                val started = synchronized(captureLock) { startCaptureLocked(captureUid, reuseEncoder = false) }
                captureStartMs = SystemClock.elapsedRealtime() - tCaptureStart
                if (!started) {
                    if (handle == sessionHandle) {
                        stopCast()
                        stopSelf()
                    }
                    return@bg
                }
                st = try {
                    fut.get()
                } catch (t: Throwable) {
                    "{\"error\":\"connect failed: ${t.message ?: t}\"}"
                }
            } else {
                st = connectJson()
            }
            val connectMs = SystemClock.elapsedRealtime() - tConnectStart
            event("连接就绪 ${connectMs}ms（其中采集启动 ${captureStartMs}ms，与握手并行）")
            if (!running.get() || handle != sessionHandle) {
                return@bg
            }
            event("connect 返回：$st")
            if (st.contains("\"error\"") && !st.contains("\"receivers\"")) {
                stopCast(); stopSelf(); return@bg
            }
            speakerVolumesMap.forEach { (ip, vol) ->
                if (vol != premute) {
                    NativeBridge.queueSetVolumeChecked(sessionHandle, ip, vol, volumeConfirmed)
                }
            }
            lastStats = st
            startLocalMonitorIfEnabled(delay)
            if (source == "app") {
                applyLocalMuteForActiveBackend()
                event(localMuteStatusZh)
                if (activeScopeMode == CaptureScopeMode.SINGLE_APP) {
                    main.post { startAutoSourceMonitor() }
                }
            } else {
                publishMute(localMute.skip("silent source"))
            }
            statsLoop()
            if (secs > 0) main.postDelayed({ event("定时 ${secs}s 到，停止"); stopCast(); stopSelf() }, secs * 1000L)
        }
        // 投送期间被系统回收也重拉：配合前台服务降低「切后台/刷抖音时掉线」概率
        return START_STICKY
    }

    private fun resolveTargetOrFail(pkgExtra: String, certExtra: String): CaptureTargetResult.Ok? {
        val store = PrefsTargetAppStore(this)
        val saved = store.loadSelection()
        val pkg = pkgExtra.ifBlank { saved?.packageName }
        val expectCert = certExtra.ifBlank { saved?.signingCertSha256 }
        val approvedShared = pkg?.let { store.loadSharedUidConsent(it) }
        val locCtx = com.cozyting.app.ui.AppLocaleManager.localizedContext(this)
        val resolver = CaptureTargetResolver(AndroidPackageIdentityLookup(this))
        return when (val r = resolver.resolveForCapture(pkg, expectCert, approvedShared)) {
            is CaptureTargetResult.Ok -> {
                // 开始时写回最新签名摘要（仍不存 UID）
                val label = saved?.label?.ifBlank { r.packageName } ?: r.packageName
                store.saveSelection(
                    com.cozyting.app.capture.TargetAppSelection(
                        packageName = r.packageName,
                        label = label,
                        signingCertSha256 = r.signingCertSha256,
                    ),
                )
                r
            }
            is CaptureTargetResult.Fail -> {
                lastFailMessage = r.localizedMessage(locCtx)
                event("目标解析失败[${r.reason}]: ${r.messageZh}")
                // 身份变化/卸载时清掉过期选择与旧授权
                if (r.reason == CaptureFailReason.NOT_FOUND ||
                    r.reason == CaptureFailReason.IDENTITY_CHANGED
                ) {
                    pkg?.let { store.clearSharedUidConsent(it) }
                    store.clearSelection()
                }
                null
            }
        }
    }

    private var statsTick = 0

    /** 码率采样的上一次总字节数与时刻（仅统计循环线程读写）。 */
    private var bitrateSampleBytes = 0L
    private var bitrateSampleAtMs = 0L

    /**
     * 实时码率估计：汇总所有存活接收端的 `bytes_written`，按两次采样的字节差 / 时间窗换算 kbps，
     * 再做 1/4 权重 EMA 抑制每秒抖动。总字节回退（重连/重建会话）或间隔过长时只重新基准，不产出伪值。
     */
    private fun sampleLiveBitrate(rawStats: String) {
        val root = JSONObject(rawStats)
        var total = 0L
        val receivers = root.optJSONArray("receivers")
        if (receivers != null) {
            for (i in 0 until receivers.length()) {
                val r = receivers.optJSONObject(i) ?: continue
                if (!r.isNull("error") && r.optString("error").isNotBlank()) continue
                total += r.optLong("bytes_written", 0L)
            }
        }
        val now = SystemClock.elapsedRealtime()
        val prevBytes = bitrateSampleBytes
        val prevAt = bitrateSampleAtMs
        bitrateSampleBytes = total
        bitrateSampleAtMs = now
        if (prevAt <= 0L || now - prevAt > 5_000L || total < prevBytes) {
            if (total == 0L) liveBitrateKbps = 0
            return
        }
        val dtMs = (now - prevAt).coerceAtLeast(1L)
        val kbps = (((total - prevBytes) * 8) / dtMs).toInt()
        liveBitrateKbps = if (liveBitrateKbps <= 0) kbps else (liveBitrateKbps * 3 + kbps) / 4
    }

    /**
     * 实时对齐：拿音箱侧每秒上报的端到端延迟（display_latency_ms 均值）作为手机侧目标，
     * 目标变了就立刻下发，闭环再自行收敛过去。这样手机不是对齐"配置的 delay"，
     * 而是对齐"音箱此刻真实播到耳朵的时间点"。
     */
    private fun syncMonitorTargetToSpeakers(raw: String) {
        val m = localMonitor ?: return
        val rs = runCatching { JSONObject(raw).optJSONArray("receivers") }.getOrNull() ?: return
        var sum = 0
        var n = 0
        for (i in 0 until rs.length()) {
            val r = rs.optJSONObject(i) ?: continue
            if (!r.isNull("error") && r.optString("error").isNotBlank()) continue
            val v = if (r.has("display_latency_ms") && !r.isNull("display_latency_ms")) {
                r.optInt("display_latency_ms", -1)
            } else {
                -1
            }
            if (v in 1..3000) { sum += v; n++ }
        }
        if (n == 0) return
        val target = (sum / n).coerceIn(80, 3000)
        localMonitorTargetMs = target
        if (lastSpeakerLatencyMs < 0 || kotlin.math.abs(target - lastSpeakerLatencyMs) >= 15) {
            lastSpeakerLatencyMs = target
            m.setTargetMs(target)
            AppLog.i(TAG, "SYNC target<-speakers ${target}ms (n=$n) phone=${m.measuredLatencyMs}ms")
        }
    }

    private fun statsLoop() {
        main.post(object : Runnable {
            override fun run() {
                if (!running.get() || handle == 0L) return
                // 手机侧实测延迟随闭环同步每秒更新，供首页设备行展示
                localMonitor?.let { localMonitorLatencyMs = it.measuredLatencyMs }
                val h = handle
                bg("stats") {
                    if (!running.get() || handle != h) return@bg
                    val rawStats = NativeBridge.stats(h)
                    if (!running.get() || handle != h) return@bg
                    lastStats = rawStats
                    runCatching { sampleLiveBitrate(rawStats) }
                    runCatching { syncMonitorTargetToSpeakers(rawStats) }
                    AppLog.i(TAG, "STATS pushed=$pushed dropped=$dropped " + lastStats)
                    runCatching {
                        val lat = JSONObject(lastStats).optJSONObject("latency")
                        if (lat != null) {
                            AppLog.i(
                                TAG,
                                "LATENCY kind=${lat.optString("kind")} e2e=${lat.opt("e2e_est_ms")} " +
                                    "ahead=${lat.opt("schedule_ahead_ms")} delay_ms=${lat.optLong("playback_delay_ms")} " +
                                    "flushed_aus=${lat.optLong("feed_flushed_aus_at_start")} " +
                                    "def=${lat.optString("definition").take(120)}",
                            )
                        }
                    }
                    if (source == "app" && pushed == 0L && !noAudioHintPosted && statsTick >= 5) {
                        noAudioHintPosted = true
                        event("未收到可捕获音频，可能未播放/禁止捕获/不支持")
                    }
                    val tick = ++statsTick
                    // 主路径为系统 MediaSession 事件回调；此处仅每 10 秒低频兜底一次且仅在快照变化时触发业务
                    if (source == "app" && tick % 10 == 0 && settingsStore.autoDetectAudioSource) {
                        main.post {
                            if (running.get() && source == "app") sessionTracker?.refresh()
                        }
                    }
                    // 文案或设备状态变化时立即刷新通知，无变化时不重复打扰系统通知栏
                    main.post { updateNotification(force = false) }
                }
                // 1s 刷新，供界面持续更新延迟诊断
                main.postDelayed(this, 1000)
            }
        })
    }

    private fun cachedDeviceNamesByIp(): Map<String, String> = runCatching {
        if (!::deviceStore.isInitialized) return@runCatching emptyMap<String, String>()
        deviceStore.loadDevices()
            .filter { it.isCastSink && it.id.isNotBlank() && it.name.isNotBlank() }
            .associate { it.id to it.name }
    }.getOrDefault(emptyMap())

    private fun formatNotificationCopy(): CastNotificationFormatter.NotificationCopy {
        val locCtx = com.cozyting.app.ui.AppLocaleManager.localizedContext(this)
        return CastNotificationFormatter.format(
            source = source,
            scopeMode = activeScopeMode,
            targetLabel = targetLabel,
            targetPackage = targetPackage,
            paused = paused,
            statsJson = lastStats,
            fallbackIps = activeInitialIps,
            deviceNamesByIp = cachedDeviceNamesByIp(),
            strings = CastNotificationFormatter.Strings.fromContext(locCtx),
        )
    }

    private fun buildNotification(copy: CastNotificationFormatter.NotificationCopy = formatNotificationCopy()): Notification {
        val locCtx = com.cozyting.app.ui.AppLocaleManager.localizedContext(this)
        val pi = { action: String, code: Int ->
            PendingIntent.getService(
                this, code,
                Intent(this, CastService::class.java).setAction(action),
                PendingIntent.FLAG_IMMUTABLE,
            )
        }
        val openQuickPanel = PendingIntent.getActivity(
            this,
            9,
            QuickCastPanelActivity.createLaunchIntent(this),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val openDevicesAction = PendingIntent.getActivity(
            this,
            3,
            QuickCastPanelActivity.createLaunchIntent(this),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = Notification.Builder(this, CHANNEL)
            .setContentTitle(copy.title)
            .setContentText(copy.collapsedText)
            .setSmallIcon(if (paused) android.R.drawable.ic_media_pause else R.drawable.ic_stat_miplay)
            .setContentIntent(openQuickPanel)
            .addAction(
                Notification.Action.Builder(
                    null,
                    locCtx.getString(R.string.cast_action_devices_volume),
                    openDevicesAction,
                ).build(),
            )
            .addAction(
                Notification.Action.Builder(
                    null,
                    if (paused) locCtx.getString(R.string.cast_action_resume) else locCtx.getString(R.string.cast_action_pause),
                    pi(if (paused) ACTION_RESUME else ACTION_PAUSE, 2),
                ).build(),
            )
            .addAction(Notification.Action.Builder(null, locCtx.getString(R.string.cast_action_stop), pi(ACTION_STOP, 1)).build())
            .setOnlyAlertOnce(true)
            .setOngoing(true)
        if (!copy.expandedText.isNullOrBlank()) {
            builder.setStyle(Notification.BigTextStyle().bigText(copy.expandedText))
        }
        return builder.build()
    }

    private fun updateNotification(force: Boolean = true) {
        if (!running.get()) return
        val copy = formatNotificationCopy()
        val signature = "${paused}|${copy.title}|${copy.collapsedText}|${copy.expandedText.orEmpty()}"
        if (!force && signature == lastNotificationSignature) return
        lastNotificationSignature = signature
        getSystemService(NotificationManager::class.java).notify(NOTIF_ID, buildNotification(copy))
    }

    private fun resolveAppLabel(pkg: String): String =
        runCatching {
            packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString()
        }.getOrDefault(pkg.substringAfterLast('.').ifBlank { pkg })

    private fun startAutoSourceMonitor() {
        val pendingInitialBlocked = initialBlockedPackage
        stopAutoSourceMonitor()
        if (!running.get() || source != "app") return
        initialBlockedPackage = pendingInitialBlocked
        initialSessionsSnapshotted = false
        blockedUntilNewPlaySeq = emptyMap()
        sessionTracker = NowPlayingTracker(
            context = this,
            onUpdate = {},
            onSessionsChanged = { sessions -> onActiveSessionsChanged(sessions) },
            publishMetadata = false,
        ).also { it.start() }
    }

    private fun stopAutoSourceMonitor() {
        sessionTracker?.stop()
        sessionTracker = null
        blockedUntilNewPlaySeq = emptyMap()
        initialBlockedPackage = null
        initialSessionsSnapshotted = false
    }

    private fun onActiveSessionsChanged(sessions: List<ActiveMediaSessionSelector.SessionSnapshot>) {
        if (!running.get() || source != "app") return
        if (!initialSessionsSnapshotted) {
            initialSessionsSnapshotted = true
            val initialBlocked = linkedMapOf<String, Long>()
            for (snap in sessions) {
                if (snap.isPlaying && snap.packageName.isNotBlank() && snap.packageName != targetPackage) {
                    val prev = initialBlocked[snap.packageName]
                    if (prev == null || snap.lastBecamePlayingSeq > prev) {
                        initialBlocked[snap.packageName] = snap.lastBecamePlayingSeq
                    }
                }
            }
            initialBlockedPackage?.let { pkg ->
                if (pkg !in initialBlocked) {
                    val maxSeq = sessions
                        .filter { it.packageName == pkg && it.isPlaying }
                        .maxOfOrNull { it.lastBecamePlayingSeq }
                    if (maxSeq != null) initialBlocked[pkg] = maxSeq
                }
            }
            blockedUntilNewPlaySeq = initialBlocked
        } else {
            blockedUntilNewPlaySeq = ActiveMediaSessionSelector.pruneBlockedPackages(
                blockedUntilNewPlaySeq = blockedUntilNewPlaySeq,
                sessions = sessions,
            )
        }

        if (!settingsStore.autoDetectAudioSource || settingsStore.sourceMode != "app") return
        val favs = targetStore.loadFavoriteSources()
        if (favs.isEmpty()) return

        val candidate = ActiveMediaSessionSelector.selectAutoDetectCandidate(
            sessions = sessions,
            favoriteSources = favs,
            isCasting = true,
            currentSelectedPackage = targetPackage,
            selfPackage = packageName,
            blockedUntilNewPlaySeq = blockedUntilNewPlaySeq,
        ) ?: return

        val decision = AutoSourceSelectionPolicy.decide(
            AutoSourceSelectionPolicy.Input(
                globalAutoDetectEnabled = settingsStore.autoDetectAudioSource,
                isCasting = true,
                sourceMode = settingsStore.sourceMode,
                currentSelectedPackage = targetPackage,
                selfPackage = packageName,
                nowPlayingPackage = candidate.packageName,
                nowPlayingIsPlaying = candidate.isPlaying,
                favoriteSources = favs,
            ),
        )
        val nextPkg = (decision as? AutoSourceSelectionPolicy.Decision.AutoSelect)?.packageName ?: return
        if (nextPkg == targetPackage || nextPkg == switchingToPackage) return
        requestHotSwitchTarget(nextPkg, resolveAppLabel(nextPkg), autoDetected = true)
    }

    private fun requestHotSwitchTarget(newPackage: String, newLabel: String, autoDetected: Boolean) {
        switchingToPackage = newPackage
        switchExecutor.execute {
            try {
                hotSwitchCaptureTarget(newPackage, newLabel, autoDetected)
            } finally {
                if (switchingToPackage == newPackage) switchingToPackage = null
            }
        }
    }

    private fun applyLocalMuteForActiveBackend() {
        if (localMonitorActive) {
            localMute.skip("local monitor owns STREAM_MUSIC")
            localMuteStatusResId = R.string.cast_mute_status_stopped
            localMuteStatusZh = "本机同步出声中（媒体音量由本机输出接管）"
            return
        }
        when (activeMuteHandling) {
            AudioCaptureBackend.LocalMuteHandling.ISOLATED_APP_LOOPBACK -> {
                localMute.skip("isolated single-app loopback mute")
                localMuteStatus = LocalOutputMute.Status.ACTIVE_VERIFIED
                localMuteStatusResId = R.string.cast_mute_status_single_app
                localMuteStatusZh = "单 App 本机静音已生效（无感环回，不影响其他 App 手机出声）"
                AppLog.i(TAG, "LOCAL_MUTE mode=ISOLATED_APP_LOOPBACK msg=$localMuteStatusZh")
            }
            AudioCaptureBackend.LocalMuteHandling.SYSTEM_ROUTE_LOOPBACK -> {
                localMute.skip("system route loopback")
                localMuteStatus = LocalOutputMute.Status.ACTIVE_VERIFIED
                localMuteStatusResId = R.string.cast_mute_status_global
                localMuteStatusZh = "全局媒体本机静音已生效（无感环回路由）"
                AppLog.i(TAG, "LOCAL_MUTE mode=SYSTEM_ROUTE_LOOPBACK msg=$localMuteStatusZh")
            }
            AudioCaptureBackend.LocalMuteHandling.KEEP_LOCAL_OUTPUT -> {
                localMuteStatusResId = 0
                publishMute(localMute.beginMuteForCast(LocalOutputMute.Policy.KEEP_LOCAL_OUTPUT))
            }
            AudioCaptureBackend.LocalMuteHandling.MANAGED_BY_GLOBAL_STREAM_MUTE -> {
                localMuteStatusResId = 0
                publishMute(localMute.beginMuteForCast(LocalOutputMute.Policy.GLOBAL_STREAM_MUTE))
            }
        }
    }

    /**
     * 在保持当前采集后端与音箱投送会话不断线的前提下，按严格单 UID 热切换捕获目标。
     * 任何解析或重建失败一律 fail-closed（尝试恢复原 UID，无法恢复则停止会话），绝不退化全系统捕获。
     */
    private fun hotSwitchCaptureTarget(newPackage: String, newLabel: String, autoDetected: Boolean) {
        synchronized(captureLock) {
            val backend = captureBackend ?: return
            if (!running.get() || source != "app" || activeScopeMode != CaptureScopeMode.SINGLE_APP) return
            if (newPackage.isBlank() || newPackage == targetPackage) return

            val locCtx = com.cozyting.app.ui.AppLocaleManager.localizedContext(this)
            val modeLabel = if (autoDetected) "自动" else "手动"
            val approvedShared = targetStore.loadSharedUidConsent(newPackage)
            val resolver = CaptureTargetResolver(AndroidPackageIdentityLookup(this))
            val resolved = when (val r = resolver.resolveForCapture(newPackage, approvedSharedUidPackages = approvedShared)) {
                is CaptureTargetResult.Ok -> r
                is CaptureTargetResult.Fail -> {
                    event("${modeLabel}切换音源被拒绝[${r.reason}]: ${r.messageZh}")
                    if (!autoDetected) {
                        hotSwitchFeedback.set(locCtx.getString(R.string.cast_hotswitch_rejected, r.localizedMessage(locCtx)))
                        main.post { targetChangeListener?.invoke() }
                    }
                    return
                }
            }
            val prevPkg = targetPackage
            val prevUid = captureUid
            val prevLabel = targetLabel.ifBlank { prevPkg.substringAfterLast('.') }
            event("正在${modeLabel}热切换音源：$prevLabel -> $newLabel（uid $prevUid -> ${resolved.uid}）")

            when (val switched = backend.hotSwitchUid(resolved.uid, activeKeepLocalOutput)) {
                is AudioCaptureBackend.StartResult.Started -> {
                    activeMuteHandling = switched.muteHandling
                    targetPackage = resolved.packageName
                    targetLabel = newLabel
                    targetAutoDetected = autoDetected
                    captureUid = resolved.uid
                    noAudioHintPosted = false
                    lastFailMessage = ""
                    targetStore.saveSelection(
                        TargetAppSelection(
                            packageName = resolved.packageName,
                            label = newLabel,
                            signingCertSha256 = resolved.signingCertSha256,
                        ),
                    )
                    if (!autoDetected) {
                        hotSwitchFeedback.set(locCtx.getString(R.string.cast_hotswitch_ok, newLabel))
                    }
                    event(
                        if (autoDetected) {
                            "已自动切换音源：$newLabel（uid=${resolved.uid}）"
                        } else {
                            "已切换音源：$newLabel（uid=${resolved.uid}）"
                        },
                    )
                    main.post {
                        updateNotification()
                        targetChangeListener?.invoke()
                    }
                }
                is AudioCaptureBackend.StartResult.Failed -> {
                    if (switched.messageZh.contains("已恢复原音源")) {
                        lastFailMessage = ""
                        event("无法热切换至 $newLabel，已保持当前音源 $prevLabel：${switched.messageZh}")
                        if (!autoDetected) {
                            hotSwitchFeedback.set(locCtx.getString(R.string.cast_hotswitch_reverted, newLabel, prevLabel))
                        }
                        main.post {
                            updateNotification()
                            targetChangeListener?.invoke()
                        }
                    } else {
                        lastFailMessage = locCtx.getString(R.string.cast_hotswitch_stopped, newLabel, switched.messageZh)
                        event(lastFailMessage)
                        main.post {
                            stopCast()
                            stopSelf()
                            targetChangeListener?.invoke()
                        }
                    }
                }
            }
        }
    }

    /** 仅停止当前采集后端（保留编码器、MediaProjection 与音箱连接）。 */
    private fun stopCaptureOnlyLocked() {
        stopPcmEncoderThread()
        val oldBackend = captureBackend
        captureBackend = null
        runCatching { oldBackend?.stop() }
    }

    /** 启动当前采集后端（MediaProjectionBackend 或 ShellCaptureBackend）；失败一律 fail-closed。 */
    private fun startCaptureLocked(uid: Int, reuseEncoder: Boolean): Boolean {
        val backend: AudioCaptureBackend = when (activeEngineMode) {
            CaptureEngineMode.STANDARD -> {
                val proj = projection
                if (proj == null) {
                    lastFailMessage = AppLocaleManager.localizedContext(this).getString(R.string.cast_err_projection_unavailable)
                    event(lastFailMessage)
                    return false
                }
                MediaProjectionBackend(
                    projection = proj,
                    isSessionRunning = { running.get() },
                    onEvent = { event(it) },
                )
            }
            CaptureEngineMode.WIRELESS_DEBUG -> {
                ShellCaptureBackend(
                    context = applicationContext,
                    isSessionRunning = { running.get() },
                    onEvent = { event(it) },
                )
            }
        }

        val enc = if (reuseEncoder && encoder != null) {
            encoder!!
        } else {
            AacEncoder(
                bitrateKbps = settingsStore.encoderBitrateKbps,
                onAu = { au ->
                    val h = handle
                    if (h != 0L) {
                        if (NativeBridge.pushAac(h, au) == 0) pushed++ else dropped++
                    }
                },
            ).also { encoder = it }
        }
        configuredBitrateKbps = enc.bitrateKbps

        pcmBlocks.set(0)
        pcmPeak = 0
        val req = AudioCaptureBackend.CaptureRequest(
            scopeMode = activeScopeMode,
            targetUid = uid,
            keepLocalOutput = activeKeepLocalOutput,
        )
        val result = backend.start(
            request = req,
            onPcmFrame = { buf, len -> onCapturedPcmFrame(enc, buf, len) },
            onFatalError = { reason ->
                lastFailMessage = reason
                event(reason)
                main.post {
                    stopCast()
                    stopSelf()
                    targetChangeListener?.invoke()
                }
            },
        )
        return when (result) {
            is AudioCaptureBackend.StartResult.Started -> {
                lastPcmAtMs = SystemClock.elapsedRealtime()
                pcmQueueDropped = 0
                pcmQueuePeakDepth = 0
                pcmQueue.clear()
                startPcmEncoderThread(enc)
                startSilenceKeeper(enc)
                captureBackend = backend
                activeMuteHandling = result.muteHandling
                true
            }
            is AudioCaptureBackend.StartResult.Failed -> {
                lastFailMessage = result.messageZh
                event(result.messageZh)
                runCatching { backend.stop() }
                false
            }
        }
    }

    /**
     * 手机出声的响度直接改系统媒体音量（STREAM_MUSIC）：
     * 投送期间应用默认会把 STREAM_MUSIC 静音，这里在开启手机输出时解除静音并设到用户选的百分比，
     * 记下原始索引与静音状态，关闭手机输出或停止投送时还原（只对本次投送有效）。
     */
    private fun applyMonitorStreamVolume(pct: Int) {
        val am = runCatching { getSystemService(AudioManager::class.java) }.getOrNull() ?: return
        if (monitorOrigVolumeIndex < 0) {
            monitorOrigVolumeIndex = am.getStreamVolume(AudioManager.STREAM_MUSIC)
            monitorOrigMuted = runCatching { am.isStreamMute(AudioManager.STREAM_MUSIC) }.getOrDefault(false)
        }
        val max = am.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
        val idx = (pct.coerceIn(0, 100) * max / 100).coerceIn(1, max)
        runCatching {
            am.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_UNMUTE, 0)
            am.setStreamVolume(AudioManager.STREAM_MUSIC, idx, 0)
        }
        monitorPct = pct.coerceIn(0, 100)
        AppLog.i(TAG, "LOCAL_MONITOR_VOL pct=$pct -> index=$idx/$max (orig=$monitorOrigVolumeIndex muted=$monitorOrigMuted)")
    }

    private fun restoreMonitorStreamVolume() {
        val am = runCatching { getSystemService(AudioManager::class.java) }.getOrNull() ?: return
        val orig = monitorOrigVolumeIndex
        if (orig < 0) return
        runCatching {
            am.setStreamVolume(AudioManager.STREAM_MUSIC, orig, 0)
            if (monitorOrigMuted) {
                am.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_MUTE, 0)
            }
        }
        monitorOrigVolumeIndex = -1
        AppLog.i(TAG, "LOCAL_MONITOR_VOL restored index=$orig muted=$monitorOrigMuted")
    }

    /** 按设置开启本机同步出声；失败只记事件，不影响投送主链路。 */
    private fun startLocalMonitorIfEnabled(delayMs: Int) {
        val modeRaw = settingsStore.localMonitorMode
        if (modeRaw == PrefsCastSettingsStore.LOCAL_MONITOR_OFF) return
        val mode = if (modeRaw == PrefsCastSettingsStore.LOCAL_MONITOR_LOW) {
            LocalMonitorOutput.Mode.LOW
        } else {
            LocalMonitorOutput.Mode.FULL
        }
        val level = if (sessionLocalMonitorLevel >= 0) sessionLocalMonitorLevel else settingsStore.localMonitorLevel
        val out = LocalMonitorOutput()
        val ok = out.start(mode, delayMs, level)
        if (ok) {
            localMonitor = out
            localMonitorActive = true
            takeOverSystemMusicVolume(level)
            applyMonitorStreamVolume(if (sessionLocalMonitorLevel >= 0) sessionLocalMonitorLevel else settingsStore.localMonitorLevel)
            event(
                if (mode == LocalMonitorOutput.Mode.LOW) {
                    "手机本机同步出声：低频单元（2.1 声道），延迟垫片 ${delayMs}ms"
                } else {
                    "手机本机同步出声：全轨（手机 + 音箱同时输出），延迟垫片 ${delayMs}ms"
                },
            )
        } else {
            event("手机本机同步出声启动失败（AudioTrack 不可用），投送不受影响")
        }
    }

    /** 接管 STREAM_MUSIC：解除静音并按电平设索引（先记录原值，停止时恢复）。 */
    private fun takeOverSystemMusicVolume(levelPct: Int) {
        val am = runCatching { getSystemService(AudioManager::class.java) }.getOrNull() ?: return
        if (musicVolBeforeMonitor < 0) {
            musicVolBeforeMonitor = runCatching { am.getStreamVolume(AudioManager.STREAM_MUSIC) }.getOrDefault(-1)
            musicMutedBeforeMonitor = runCatching { am.isStreamMute(AudioManager.STREAM_MUSIC) }.getOrDefault(false)
        }
        runCatching { am.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_UNMUTE, 0) }
        applySystemMusicLevel(levelPct)
        event("本机出声接管系统媒体音量（原 ${musicVolBeforeMonitor}，静音=${musicMutedBeforeMonitor}）")
    }

    private fun applySystemMusicLevel(levelPct: Int) {
        val am = runCatching { getSystemService(AudioManager::class.java) }.getOrNull() ?: return
        val max = runCatching { am.getStreamMaxVolume(AudioManager.STREAM_MUSIC) }.getOrDefault(15)
        val idx = ((levelPct.coerceIn(0, 100) * max) / 100).coerceIn(0, max)
        runCatching { am.setStreamVolume(AudioManager.STREAM_MUSIC, idx, 0) }
    }

    /** 恢复开本机出声前的媒体音量与静音状态；重复调用安全。 */
    private fun restoreSystemMusicVolume() {
        if (musicVolBeforeMonitor < 0) return
        val am = runCatching { getSystemService(AudioManager::class.java) }.getOrNull()
        if (am != null) {
            runCatching { am.setStreamVolume(AudioManager.STREAM_MUSIC, musicVolBeforeMonitor, 0) }
            if (musicMutedBeforeMonitor) {
                runCatching { am.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_MUTE, 0) }
            }
        }
        musicVolBeforeMonitor = -1
        musicMutedBeforeMonitor = false
    }

    private fun stopLocalMonitor() {
        restoreMonitorStreamVolume()
        localMonitorActive = false
        localMonitorLatencyMs = -1
        val m = localMonitor ?: return
        localMonitor = null
        runCatching { m.close() }
    }

    /** 采集线程回调：只做一次拷贝入队，绝不在这里阻塞编码器。 */
    private fun onCapturedPcmFrame(enc: AacEncoder, buf: ByteArray, len: Int) {
        if (paused || !running.get()) return
        lastPcmAtMs = SystemClock.elapsedRealtime()
        val n = minOf(len, PCM_BLOCK_BYTES)
        if (n <= 0) return
        val block = pcmPool.poll() ?: PcmBlock(ByteArray(PCM_BLOCK_BYTES))
        System.arraycopy(buf, 0, block.data, 0, n)
        block.len = n
        // 队列满：丢最旧一块保住最新（宁可跳一小段，也不让采集线程等待）。
        if (!pcmQueue.offer(block)) {
            val old = pcmQueue.poll()
            if (old != null) pcmPool.offer(old)
            if (!pcmQueue.offer(block)) pcmPool.offer(block)
            pcmQueueDropped++
        }
        val depth = pcmQueue.size
        if (depth > pcmQueuePeakDepth) pcmQueuePeakDepth = depth
        pcmEncoderRunning = true
        val t = pcmEncoderThread
        if (t == null || !t.isAlive) startPcmEncoderThread(enc)
    }

    private fun startPcmEncoderThread(enc: AacEncoder) {
        if (pcmEncoderRunning && pcmEncoderThread?.isAlive == true) return
        pcmEncoderRunning = true
        val t = Thread({ pcmEncoderLoop(enc) }, "pcm-encode")
        t.isDaemon = true
        pcmEncoderThread = t
        t.start()
    }

    private fun stopPcmEncoderThread() {
        pcmEncoderRunning = false
        val t = pcmEncoderThread
        pcmEncoderThread = null
        if (t != null && t !== Thread.currentThread()) runCatching { t.join(600) }
        pcmQueue.clear()
        pcmQueueDropped = 0
        pcmQueuePeakDepth = 0
    }

    /** 独立编码线程：本机出声旁路 + 电平探针 + AAC 编码 + pushAac，都在这里做，慢一点也不会丢采集。 */
    private fun pcmEncoderLoop(enc: AacEncoder) {
        runCatching {
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_AUDIO)
        }
        while (pcmEncoderRunning && running.get()) {
            val block = try {
                pcmQueue.poll(50, TimeUnit.MILLISECONDS)
            } catch (e: InterruptedException) {
                break
            }
            if (block == null) continue
            runCatching { processPcmBlock(enc, block.data, block.len) }
            pcmPool.offer(block)
        }
    }

    private fun processPcmBlock(enc: AacEncoder, buf: ByteArray, len: Int) {
        // 旁路给手机本机出声（非阻塞写入，缓冲满即丢帧，绝不拖慢编码）
        localMonitor?.write(buf, len)
        var i = 0
        while (i + 1 < len) {
            val s = (buf[i].toInt() and 0xff) or (buf[i + 1].toInt() shl 8)
            val a = kotlin.math.abs(s.toShort().toInt())
            if (a > pcmPeak) pcmPeak = a
            i += 2
        }
        val blocks = pcmBlocks.incrementAndGet().toLong()
        if (blocks % 12 == 0L) {
            val snap = PcmProbe.analyzeInterleavedS16LeStereo(buf, len)
            if (BuildConfig.IS_ACCEPTANCE) {
                lastPcmProbe =
                    "RMS=${"%.0f".format(snap.rms)} peak=${snap.peak} " +
                        "A=${"%.2e".format(snap.energyA)} B=${"%.2e".format(snap.energyB)} " +
                        "⇒ ${snap.dominant} | ${snap.verdictZh}"
                AppLog.i(TAG, "PCM_PROBE $lastPcmProbe")
            }
            if (activeMuteHandling == AudioCaptureBackend.LocalMuteHandling.MANAGED_BY_GLOBAL_STREAM_MUTE) {
                val prevLocked = localMute.snapshot().probeLocked
                val muteSnap = localMute.onCaptureEnergy(snap.rms)
                if (muteSnap.status != localMuteStatus || muteSnap.probeLocked != prevLocked) {
                    publishMute(muteSnap)
                    event(muteSnap.messageZh)
                }
            }
        }
        if (blocks % 470 == 0L) {
            AppLog.i(
                TAG,
                "capture blocks=$blocks peak=$pcmPeak aacProduced=${enc.produced} " +
                    "queue=${pcmQueue.size}/${PCM_QUEUE_BLOCKS} peakDepth=$pcmQueuePeakDepth " +
                    "queueDropped=$pcmQueueDropped silentSub=${enc.silentSubstitutions} " +
                    "codecReset=${enc.codecResets}",
            )
            pcmPeak = 0
        }
        synchronized(enc) { enc.encode(buf, len) }
    }

    /**
     * 断流保活：目标 App 静音、切到抖音、或界面不在前台时，采集可能长时间没有 PCM。
     * 音箱端收不到 AU 会判超时并断开连接，所以这里按 21.3ms/帧的节奏补静音 AAC，
     * 既保住 RTSP/RTP 会话，也让手机本机出声的时钟不空洞。
     */
    private fun startSilenceKeeper(enc: AacEncoder) {
        val keeper = Thread({
            val silence = ByteArray(4096)
            var announced = false
            while (running.get() && handle != 0L) {
                Thread.sleep(21)
                if (paused) continue
                if (SystemClock.elapsedRealtime() - lastPcmAtMs < 120) continue
                if (!running.get()) break
                runCatching {
                    synchronized(enc) { enc.encode(silence, silence.size) }
                    localMonitor?.write(silence, silence.size)
                }
                silenceFilledMs += 21
                if (!announced && silenceFilledMs > 420) {
                    announced = true
                    event("采集断流，已自动补静音保住连接")
                }
                if (silenceFilledMs > 420 && SystemClock.elapsedRealtime() - lastPcmAtMs < 120) {
                    announced = false
                }
            }
        }, "silence-keeper")
        keeper.isDaemon = true
        keeper.start()
    }

    private fun abortEarlyStart() {
        running.set(false)
        lastStats = ""
        activeInitialIps = emptyList()
        clearActiveReceiverIps()
        lastNotificationSignature = ""
        releaseLocks()
        runCatching { getSystemService(NotificationManager::class.java).cancel(NOTIF_ID) }
        QuickSettingsTileCompat.requestListeningState(this)
        stopSelf()
        main.post { targetChangeListener?.invoke() }
    }

    private fun stopCast() {
        if (!running.getAndSet(false)) return
        liveBitrateKbps = 0
        bitrateSampleBytes = 0L
        bitrateSampleAtMs = 0L
        event("停止投送并清理资源")
        switchingToPackage = null
        hotSwitchFeedback.set("")
        main.post { stopAutoSourceMonitor() }
        val wasLoopbackMute = activeMuteHandling == AudioCaptureBackend.LocalMuteHandling.ISOLATED_APP_LOOPBACK ||
            activeMuteHandling == AudioCaptureBackend.LocalMuteHandling.SYSTEM_ROUTE_LOOPBACK
        if (wasLoopbackMute) {
            localMute.skip("stopped")
            localMuteStatus = LocalOutputMute.Status.IDLE
            localMuteStatusResId = R.string.cast_mute_status_stopped
            localMuteStatusZh = "本机出声（已停止投送）"
        } else {
            localMuteStatusResId = 0
            publishMute(localMute.restore())
        }
        activeMuteHandling = AudioCaptureBackend.LocalMuteHandling.MANAGED_BY_GLOBAL_STREAM_MUTE
        stopLocalMonitor()
        synchronized(captureLock) {
            stopPcmEncoderThread()
            stopCaptureOnlyLocked()
            encoder?.release(); encoder = null
            runCatching { projection?.stop() }
            projection = null
        }
        val h = handle
        handle = 0L
        lastStats = ""
        // 先快照：下面会把 activeInitialIps 和接收者集合清空，之后就没法知道该拆哪几台了
        val teardownIps = (activeInitialIps + activeReceiverIps()).distinct()
        rememberCastingIps(teardownIps)
        activeInitialIps = emptyList()
        clearActiveReceiverIps()
        lastNotificationSignature = ""
        if (h != 0L) {
            // 阻塞等拆流真正写完再往下走：以前是 detached 线程，服务一停进程被回收，
            // CLOSE 根本没发出去，音箱留在 mirroring 态 → 系统级 MiPlay 搜不到它。
            val latch = CountDownLatch(1)
            Thread({
                runCatching {
                    val finalStats = NativeBridge.stats(h)
                    AppLog.i(TAG, "FINAL $finalStats")
                    NativeBridge.stop(h)
                }.onFailure { AppLog.w(TAG, "stop 异常: ${it.message}") }
                latch.countDown()
            }, "cast-stop").apply {
                priority = Thread.MAX_PRIORITY
                isDaemon = false
                start()
            }
            runCatching { latch.await(STOP_WAIT_MS, TimeUnit.MILLISECONDS) }
        }
        // 句柄已丢 / 拆流超时 / 中途失败时再按 IP 逐台兜底补 CLOSE
        teardownSpeakers(teardownIps, TEARDOWN_WAIT_MS)
        activeGrantSession?.let { sessionPolicy.hasReusableGrant(it) }
        activeGrantSession = null
        captureUid = -1
        releaseLocks()
        // 通知可被用户关掉后仍可通过 App 停止；这里主动取消 ongoing
        runCatching { getSystemService(NotificationManager::class.java).cancel(NOTIF_ID) }
        QuickSettingsTileCompat.requestListeningState(this)
        main.post { targetChangeListener?.invoke() }
    }

    override fun onDestroy() {
        stopCast()
        stopAutoSourceMonitor()
        switchExecutor.shutdownNow()
        super.onDestroy()
    }

    private fun acquireLocks() {
        val wm = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        @Suppress("DEPRECATION")
        wifiLock = wm.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "miplay")
            .apply { setReferenceCounted(false); acquire() }
        wakeLock = (getSystemService(Context.POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "miplay:cast")
            .apply { setReferenceCounted(false); acquire(6 * 60 * 60 * 1000L) }
        val pm = getSystemService(PowerManager::class.java)
        val exempt = pm.isIgnoringBatteryOptimizations(packageName)
        AppLog.i(
            TAG,
            "locks acquired; wakeHeld=${wakeLock?.isHeld} wifiHeld=${wifiLock?.isHeld} battery-exempt=$exempt" +
                if (exempt) "" else "（部分品牌后台仍可能冻结，省电豁免≠保活保证）",
        )
    }

    private fun releaseLocks() {
        runCatching { if (wifiLock?.isHeld == true) wifiLock?.release() }
        runCatching { if (wakeLock?.isHeld == true) wakeLock?.release() }
        wifiLock = null
        wakeLock = null
        AppLog.i(TAG, "locks released")
    }

    private fun startForegroundCompat() {
        val locCtx = com.cozyting.app.ui.AppLocaleManager.localizedContext(this)
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, locCtx.getString(R.string.cast_channel_name), NotificationManager.IMPORTANCE_LOW))
        val type = if (projectionType) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
        } else {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        }
        val copy = formatNotificationCopy()
        lastNotificationSignature = "${paused}|${copy.title}|${copy.collapsedText}|${copy.expandedText.orEmpty()}"
        startForeground(NOTIF_ID, buildNotification(copy), type)
        QuickSettingsTileCompat.requestListeningState(this)
    }
}
