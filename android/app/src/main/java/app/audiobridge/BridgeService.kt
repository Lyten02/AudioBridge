package app.audiobridge

import android.Manifest
import android.annotation.SuppressLint
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.database.ContentObserver
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlin.math.roundToInt
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/**
 * Keeps the native client connected in the background.
 *
 * Starts with FGS type connectedDevice only (allowed from BOOT_COMPLETED and background restarts). The microphone
 * type is added only from a while-in-use context: the visible activity ([ACTION_FOREGROUND]) or the user tapping the
 * notification action ([ACTION_ENABLE_MIC]). Once held it is kept whenever RECORD_AUDIO is granted, independent of the
 * user's mic switch, so a PC can switch the mic on remotely in the background ([StatusListener.onRemoteMic]). Native
 * mic capture needs both the switch and the type ([NativeBridge.setMicState]).
 *
 * It also owns [HeadsetControl], the media session that forwards headphone buttons to a PC. That needs no extra FGS
 * type or permission: media keys are delivered to the session by the system, also with the screen off.
 */
class BridgeService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private lateinit var prefs: Prefs
    private lateinit var notifications: NotificationManager
    private lateinit var audio: AudioManager
    private lateinit var headset: HeadsetControl
    private val scope = MainScope()

    /** Last JSON array handed to [NativeBridge.setPeers]. */
    private var appliedPeers: String? = null

    /** Last JSON array handed to [NativeBridge.setMuted]. */
    private var appliedMuted: String? = null
    private var fgsType = NOT_FOREGROUND
    private var shownNotificationKey: String? = null

    private var wifiLock: WifiManager.WifiLock? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var connectLock: PowerManager.WakeLock? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null

    /** Last media volume percent handed to [NativeBridge.setVolume]. */
    private var reportedVolume: Int? = null

    /** Volume changes are persisted to Settings.System: the public change signal for STREAM_MUSIC. */
    private val volumeObserver = object : ContentObserver(main) {
        override fun onChange(selfChange: Boolean) = reportVolume()
    }

    private val statusListener = object : StatusListener {
        override fun onStatus(json: String) {
            val status = try {
                BridgeStatus.parse(json)
            } catch (e: Exception) {
                Log.w(TAG, "bad status json: $json", e)
                return
            }
            StatusHub.status.value = status
            main.post { onStatusChanged(status) }
        }

        override fun onRemoteMic(enabled: Boolean) {
            main.post { applyRemoteMic(enabled) }
        }

        override fun onRemoteVolume(percent: Int) {
            main.post { applyRemoteVolume(percent) }
        }
    }

    private val unlockReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == Intent.ACTION_USER_PRESENT) tryPromoteMic()
        }
    }

    private fun tryPromoteMic() {
        val now = SystemClock.elapsedRealtime()
        if (!WatchdogPolicy.shouldPromoteMic(
                prefs.shouldRun(), prefs.micEnabled.value, hasRecordAudio(), isMicType(fgsType),
                Settings.canDrawOverlays(this), getSystemService(KeyguardManager::class.java).isKeyguardLocked,
                now, lastPromotion,
            )
        ) return
        lastPromotion = now
        try {
            startActivity(
                Intent(this, MicPromoteActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION),
            )
        } catch (e: RuntimeException) {
            Log.w(TAG, "Cannot launch mic promotion", e)
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        prefs = Prefs.get(this)
        notifications = getSystemService(NotificationManager::class.java)
        audio = getSystemService(AudioManager::class.java)
        ContextCompat.registerReceiver(
            this, unlockReceiver, IntentFilter(Intent.ACTION_USER_PRESENT), ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        createChannel()
        Native.ensureInit(this)
        NativeBridge.setListener(statusListener)
        contentResolver.registerContentObserver(Settings.System.CONTENT_URI, true, volumeObserver)
        reportVolume()
        registerNetworkCallback()
        headset = HeadsetControl(this, audio)
        // Settings and the PC list change from the activity; status changes come through onStatusChanged.
        scope.launch { combine(prefs.headset, prefs.pcs) { _, _ -> }.collect { refreshHeadset() } }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_ENABLE_MIC -> prefs.setMicEnabled(true)
            ACTION_DISABLE_MIC -> prefs.setMicEnabled(false)
            ACTION_MUTE_ALL -> prefs.setAllMuted(true)
            ACTION_UNMUTE_ALL -> prefs.setAllMuted(false)
        }
        val promote = intent?.action == ACTION_FOREGROUND || intent?.action == ACTION_ENABLE_MIC
        if (!updateForeground(promote)) {
            stopSelf()
            return START_NOT_STICKY
        }

        val pcs = prefs.pcs.value
        // Switched off by the user (or nothing paired): a sticky restart or a late start must not keep it running.
        // The foreground start above is still required before stopping (startForegroundService contract).
        if (!prefs.shouldRun()) {
            WatchdogReceiver.schedule(this, false)
            stopSelf()
            return START_NOT_STICKY
        }
        // Mutes first, so a newly added muted PC never plays.
        val muted = PairedPc.mutedIdsJson(pcs)
        if (muted != appliedMuted) {
            NativeBridge.setMuted(muted)
            appliedMuted = muted
            refreshNotification(force = false)
        }
        val uris = PairedPc.urisJson(pcs)
        if (uris != appliedPeers) {
            NativeBridge.setPeers(uris)
            appliedPeers = uris
        }
        if (!running) WatchdogReceiver.schedule(this, true)
        running = true
        when (intent?.action) {
            ACTION_WAKE -> {
                // The dial must finish with the screen off; nothing keeps the CPU awake until audio streams.
                holdForConnect()
                NativeBridge.wake()
            }
            ACTION_FOREGROUND, ACTION_ENABLE_MIC, ACTION_UNMUTE_ALL -> NativeBridge.wake()
        }
        // Boot or a sticky restart can arrive after the first unlock broadcast.
        if (intent?.action == ACTION_WAKE || intent?.action == null) tryPromoteMic()
        return START_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        WatchdogReceiver.schedule(this, prefs.shouldRun(), taskRemoved = true)
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        running = false
        unregisterReceiver(unlockReceiver)
        scope.cancel()
        headset.release()
        StatusHub.mediaTargetId.value = null
        contentResolver.unregisterContentObserver(volumeObserver)
        NativeBridge.setListener(null)
        NativeBridge.setMicState(false, false)
        NativeBridge.setPeers("[]")
        appliedPeers = null
        appliedMuted = null
        networkCallback?.let { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(it) }
        networkCallback = null
        main.removeCallbacksAndMessages(null)
        // Callbacks the native thread posts from now on must not touch the stopped service.
        fgsType = NOT_FOREGROUND
        setStreamingLocks(false)
        connectLock?.takeIf { it.isHeld }?.release()
        StatusHub.status.value = BridgeStatus.IDLE
        StatusHub.micForeground.value = false
        super.onDestroy()
    }

    private fun hasRecordAudio() =
        ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    /**
     * (Re)enters the foreground with the right types. [promote] means we are in a while-in-use context and may add
     * the microphone type. Returns false if the service could not become foreground at all.
     */
    private fun updateForeground(promote: Boolean): Boolean {
        // Kept regardless of the user's switch: a PC may switch the mic on while the app is in the background.
        val wantMic = hasRecordAudio()
        val holdsMic = fgsType != NOT_FOREGROUND && (fgsType and MIC_TYPE) == MIC_TYPE
        val desired = if (wantMic && (promote || holdsMic)) BASE_TYPE or MIC_TYPE else BASE_TYPE

        if (desired != fgsType) {
            // Native capture must stop before the microphone FGS type goes away.
            if (!isMicType(desired)) revokeMic()
            fgsType = try {
                startForegroundTyped(desired)
                desired
            } catch (e: RuntimeException) {
                // SecurityException / ForegroundServiceStartNotAllowedException: mic not allowed from this context.
                if (desired == BASE_TYPE) {
                    Log.e(TAG, "cannot enter foreground", e)
                    return false
                }
                Log.w(TAG, "microphone FGS type refused; continuing without mic", e)
                try {
                    startForegroundTyped(BASE_TYPE)
                } catch (e2: RuntimeException) {
                    Log.e(TAG, "cannot enter foreground", e2)
                    return false
                }
                BASE_TYPE
            }
        } else {
            refreshNotification(force = true)
        }
        applyMicState()
        return true
    }

    private fun startForegroundTyped(type: Int) {
        val notification = buildNotification(StatusHub.status.value, micReady = isMicType(type))
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
        shownNotificationKey = notificationKey(StatusHub.status.value, isMicType(type))
    }

    /** [type] includes the microphone FGS type and RECORD_AUDIO is granted: the phone may record (mic ready). */
    private fun isMicType(type: Int): Boolean =
        type != NOT_FOREGROUND && (type and MIC_TYPE) == MIC_TYPE && hasRecordAudio()

    private fun applyMicState() {
        val ready = isMicType(fgsType)
        StatusHub.micForeground.value = ready
        NativeBridge.setMicState(prefs.micEnabled.value, ready)
    }

    private fun revokeMic() {
        StatusHub.micForeground.value = false
        NativeBridge.setMicState(prefs.micEnabled.value, false)
    }

    /** A PC switched the phone mic: same as the user's switch (the microphone type is never added from here). */
    private fun applyRemoteMic(on: Boolean) {
        if (fgsType == NOT_FOREGROUND) return
        Log.i(TAG, "mic switched ${if (on) "on" else "off"} by a PC")
        prefs.setMicEnabled(on)
        if (updateForeground(promote = false) && on) tryPromoteMic()
    }

    private fun onStatusChanged(status: BridgeStatus) {
        if (fgsType == NOT_FOREGROUND) return
        setStreamingLocks(status.isStreaming)
        refreshNotification(force = false)
        refreshHeadset()
    }

    private fun refreshHeadset() {
        headset.update(StatusHub.status.value, prefs.pcs.value, prefs.headset.value)
    }

    // region locks

    private fun setStreamingLocks(streaming: Boolean) {
        if (streaming) acquireStreamingLocks() else releaseStreamingLocks()
    }

    @SuppressLint("WakelockTimeout") // Held exactly while audio streams; released as soon as both directions idle.
    private fun acquireStreamingLocks() {
        val wifi = wifiLock ?: createWifiLock().also { wifiLock = it }
        if (!wifi.isHeld) wifi.acquire()
        val wake = wakeLock ?: getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "AudioBridge:stream")
            .apply { setReferenceCounted(false) }
            .also { wakeLock = it }
        if (!wake.isHeld) wake.acquire()
    }

    private fun releaseStreamingLocks() {
        wifiLock?.takeIf { it.isHeld }?.release()
        wakeLock?.takeIf { it.isHeld }?.release()
    }

    /** Keeps the CPU awake for one connection attempt after a wake request; released by its timeout. */
    private fun holdForConnect() {
        val lock = connectLock ?: getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "AudioBridge:connect")
            .apply { setReferenceCounted(false) }
            .also { connectLock = it }
        lock.acquire(CONNECT_HOLD_MS)
    }

    private fun createWifiLock(): WifiManager.WifiLock {
        val wifi = applicationContext.getSystemService(WifiManager::class.java)
        val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        } else {
            @Suppress("DEPRECATION")
            WifiManager.WIFI_MODE_FULL_HIGH_PERF
        }
        return wifi.createWifiLock(mode, "AudioBridge:stream").apply { setReferenceCounted(false) }
    }

    // endregion

    // region network

    private fun registerNetworkCallback() {
        val cm = getSystemService(ConnectivityManager::class.java)
        val callback = object : ConnectivityManager.NetworkCallback() {
            private var current: Network? = null
            private var addresses: List<String> = emptyList()
            private var initial = true
            private val link = LinkTracker()

            override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) {
                // With a VPN the default network stays the same when Wi-Fi and cellular switch; its capabilities
                // follow the network below it.
                val change = link.update(
                    wifi = networkCapabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
                        networkCapabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET),
                    metered = !networkCapabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED),
                ) ?: return
                NativeBridge.setMetered(change.metered)
                if (!change.first) NativeBridge.networkChanged()
                if (change.joinedWifi) NativeBridge.wake()
            }

            override fun onAvailable(network: Network) {
                if (network == current) return
                current = network
                addresses = emptyList()
                if (initial) {
                    initial = false
                } else {
                    NativeBridge.networkChanged()
                }
            }

            override fun onLost(network: Network) {
                if (network != current) return
                current = null
                addresses = emptyList()
                initial = false
                link.lost()
                NativeBridge.networkChanged()
            }

            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                if (network != current) return
                val now = linkProperties.linkAddresses.map { it.toString() }.sorted()
                val changed = addresses.isNotEmpty() && now != addresses
                addresses = now
                if (changed) NativeBridge.networkChanged()
            }
        }
        cm.registerDefaultNetworkCallback(callback)
        networkCallback = callback
    }

    // endregion

    // region volume

    private fun streamMinVolume(): Int =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) audio.getStreamMinVolume(AudioManager.STREAM_MUSIC) else 0

    /** Media (STREAM_MUSIC) volume in percent of its range; -1 if it cannot be read or changed. */
    private fun mediaVolumePercent(): Int {
        val min = streamMinVolume()
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        if (audio.isVolumeFixed || max <= min) return -1
        val index = audio.getStreamVolume(AudioManager.STREAM_MUSIC)
        return ((index - min) * 100f / (max - min)).roundToInt().coerceIn(0, 100)
    }

    /** Reports the media volume to native (and so to every PC) when it changed. */
    private fun reportVolume() {
        val percent = mediaVolumePercent()
        if (percent == reportedVolume) return
        reportedVolume = percent
        NativeBridge.setVolume(percent)
    }

    /** A PC set the phone's media volume, in percent. */
    private fun applyRemoteVolume(percent: Int) {
        if (fgsType == NOT_FOREGROUND) return
        val min = streamMinVolume()
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        val index = (min + (max - min) * percent.coerceIn(0, 100) / 100f).roundToInt()
        try {
            audio.setStreamVolume(AudioManager.STREAM_MUSIC, index, 0)
        } catch (e: SecurityException) {
            // Do Not Disturb policy may refuse volume changes.
            Log.w(TAG, "media volume change refused", e)
            return
        }
        // Settings.System is written with a delay; report the new level right away.
        reportVolume()
    }

    // endregion

    // region notification

    private fun createChannel() {
        ensureStatusChannel(this)
    }

    private fun notificationKey(status: BridgeStatus, micReady: Boolean): String =
        "${notificationText(status)}|$micReady|${status.micCapturing}|${prefs.micEnabled.value}|${hasRecordAudio()}|${allMuted()}"

    private fun allMuted(): Boolean = prefs.pcs.value.let { pcs -> pcs.isNotEmpty() && pcs.all { it.muted } }

    private fun refreshNotification(force: Boolean) {
        val status = StatusHub.status.value
        val micReady = isMicType(fgsType)
        val key = notificationKey(status, micReady)
        if (!force && key == shownNotificationKey) return
        shownNotificationKey = key
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        notifications.notify(NOTIFICATION_ID, buildNotification(status, micReady))
    }

    /** "Подключено: LYTEN, LAPTOP" / "Подключение…" / "Нет связи"; a single connected PC also shows its path. */
    private fun notificationText(status: BridgeStatus): String {
        val connected = status.connectedPeers
        val onlyPath = connected.singleOrNull()?.path
        return when {
            onlyPath != null -> getString(R.string.notif_connected_one_path, connected[0].name, getString(pathLabel(onlyPath)))
            connected.isNotEmpty() -> getString(R.string.notif_connected, connected.joinToString(", ") { it.name })
            status.peers.any { it.reachability == Reachability.Connecting } -> getString(R.string.notif_connecting)
            status.dormant -> getString(R.string.notif_dormant)
            else -> getString(R.string.notif_offline)
        }
    }

    private fun buildNotification(status: BridgeStatus, micReady: Boolean): Notification {
        val text = notificationText(status)
        val openApp = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val builder = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(text)
            .setContentIntent(openApp)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setShowWhen(false)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setVisibility(NotificationCompat.VISIBILITY_SECRET)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)

        // The switch is on and the phone may record: offer "mic off"; otherwise "mic on".
        val micOn = micReady && prefs.micEnabled.value
        when {
            micOn && status.micCapturing -> builder.setSubText(getString(R.string.notif_mic_live))
            micOn -> builder.setSubText(getString(R.string.notif_mic_ready))
            else -> Unit
        }

        // At most three actions are shown: with no PC to hear, "connect" replaces the mute action.
        if (status.dormant) {
            builder.addAction(R.drawable.ic_computer, getString(R.string.notif_action_connect), servicePendingIntent(ACTION_WAKE, 6))
        } else if (allMuted()) {
            builder.addAction(R.drawable.ic_volume_up, getString(R.string.notif_action_unmute_all), servicePendingIntent(ACTION_UNMUTE_ALL, 5))
        } else {
            builder.addAction(R.drawable.ic_volume_off, getString(R.string.notif_action_mute_all), servicePendingIntent(ACTION_MUTE_ALL, 4))
        }
        if (micOn) {
            builder.addAction(
                R.drawable.ic_mic,
                getString(R.string.notif_action_mic_off),
                servicePendingIntent(ACTION_DISABLE_MIC, 2),
            )
        } else {
            val action = if (hasRecordAudio()) {
                servicePendingIntent(ACTION_ENABLE_MIC, 1)
            } else {
                // Permission has to be requested from the activity.
                PendingIntent.getActivity(
                    this,
                    3,
                    Intent(this, MainActivity::class.java)
                        .setAction(MainActivity.ACTION_REQUEST_MIC)
                        .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                )
            }
            builder.addAction(R.drawable.ic_mic, getString(R.string.notif_action_mic_on), action)
        }
        return builder.build()
    }

    private fun servicePendingIntent(action: String, requestCode: Int): PendingIntent =
        PendingIntent.getService(
            this,
            requestCode,
            Intent(this, BridgeService::class.java).setAction(action),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

    // endregion

    companion object {
        internal var running = false
            private set
        private var lastPromotion: Long? = null
        private const val TAG = "AudioBridge"
        const val CHANNEL_ID = "status_quiet"
        private const val LEGACY_CHANNEL_ID = "status"
        private const val NOTIFICATION_ID = 1

        /**
         * Dedicated minimum-importance channel for the foreground service.
         * Deletes the legacy IMPORTANCE_LOW channel so upgrades start minimized and without duplicate channels.
         */
        fun ensureStatusChannel(context: Context) {
            val nm = context.getSystemService(NotificationManager::class.java) ?: return
            nm.deleteNotificationChannel(LEGACY_CHANNEL_ID)
            if (nm.getNotificationChannel(CHANNEL_ID) != null) return
            val channel = NotificationChannel(
                CHANNEL_ID,
                context.getString(R.string.channel_status),
                NotificationManager.IMPORTANCE_MIN,
            ).apply {
                description = context.getString(R.string.channel_status_desc)
                setSound(null, null)
                enableVibration(false)
                setShowBadge(false)
                lockscreenVisibility = NotificationCompat.VISIBILITY_SECRET
            }
            nm.createNotificationChannel(channel)
        }

        fun isStatusChannelHidden(context: Context): Boolean {
            ensureStatusChannel(context)
            val nm = context.getSystemService(NotificationManager::class.java) ?: return false
            if (!nm.areNotificationsEnabled()) return true
            val ch = nm.getNotificationChannel(CHANNEL_ID) ?: return false
            return ch.importance == NotificationManager.IMPORTANCE_NONE
        }

        fun statusChannelSettingsIntent(context: Context): Intent {
            ensureStatusChannel(context)
            return Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                .putExtra(Settings.EXTRA_CHANNEL_ID, CHANNEL_ID)
        }
        private const val NOT_FOREGROUND = -1
        private const val CONNECT_HOLD_MS = 20_000L

        /** Sent by the visible activity: a while-in-use context, so the microphone type may be added. */
        const val ACTION_FOREGROUND = "app.audiobridge.action.FOREGROUND"
        const val ACTION_ENABLE_MIC = "app.audiobridge.action.ENABLE_MIC"
        const val ACTION_DISABLE_MIC = "app.audiobridge.action.DISABLE_MIC"
        const val ACTION_MUTE_ALL = "app.audiobridge.action.MUTE_ALL"
        const val ACTION_UNMUTE_ALL = "app.audiobridge.action.UNMUTE_ALL"

        private val BASE_TYPE =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE else 0

        /** Before API 30 there is no microphone type and no while-in-use restriction, so 0 means "always allowed". */
        private val MIC_TYPE =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0

        /** Starts (or pokes) the service. [fromForeground] = called from the visible activity. */
        fun start(context: Context, fromForeground: Boolean) {
            val intent = Intent(context, BridgeService::class.java)
            if (fromForeground) intent.action = ACTION_FOREGROUND
            ContextCompat.startForegroundService(context, intent)
        }

        fun stop(context: Context) {
            WatchdogReceiver.schedule(context, false)
            context.stopService(Intent(context, BridgeService::class.java))
        }
    }
}

fun pathLabel(path: PathKind): Int = when (path) {
    PathKind.Lan -> R.string.path_lan
    PathKind.Tailscale -> R.string.path_tailscale
    PathKind.Direct -> R.string.path_direct
    PathKind.Relay -> R.string.path_relay
}
