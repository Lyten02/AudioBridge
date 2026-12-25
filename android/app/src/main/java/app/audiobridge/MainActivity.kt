package app.audiobridge

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.util.Log
import android.widget.Toast
import androidx.core.net.toUri
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine

/**
 * Hosts the Flutter screen (app/) and owns everything that needs a visible activity: pairing by QR or deep link,
 * permissions and the system screens of the setup steps. The screen reaches it through [UiChannel].
 */
class MainActivity : FlutterActivity(), UiHost {
    private val prefs by lazy { Prefs.get(this) }
    private var channel: UiChannel? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        channel = UiChannel(flutterEngine.dartExecutor.binaryMessenger, this, this)
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        channel?.close()
        channel = null
        super.cleanUpFlutterEngine(flutterEngine)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) handleIntent(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        // Visible activity = while-in-use context: lets the service (re)acquire the microphone FGS type.
        startBridge()
        // System-owned settings (permissions, battery) may have changed meanwhile.
        UiFacts.refresh()
    }

    private fun handleIntent(intent: Intent?) {
        intent ?: return
        val data = intent.data
        when {
            intent.action == Intent.ACTION_VIEW && data?.scheme == "audiobridge" && data.host == "pair" ->
                pair(data.toString())
            intent.action == ACTION_REQUEST_MIC -> setMic(true)
        }
    }

    // region pairing

    override fun scan() {
        val options = GmsBarcodeScannerOptions.Builder()
            .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
            .enableAutoZoom()
            .build()
        GmsBarcodeScanning.getClient(this, options)
            .startScan()
            .addOnSuccessListener { barcode -> pair(barcode.rawValue.orEmpty()) }
            .addOnFailureListener { e ->
                Log.w(TAG, "code scanner failed", e)
                showMessage(getString(R.string.scan_failed))
            }
    }

    /** Adds the PC behind a pairing URI (a secret: never logged); the user sees the outcome as a toast. */
    private fun pair(uri: String) {
        val trimmed = uri.trim()
        val pc = PairedPc.fromParseResult(trimmed, NativeBridge.parsePairing(trimmed))
        if (pc == null) {
            showMessage(getString(R.string.scan_invalid))
            return
        }
        val known = prefs.pcs.value.any { it.id == pc.id }
        prefs.addPc(pc)
        startBridge()
        showMessage(getString(if (known) R.string.pc_updated else R.string.pc_added, pc.name))
    }

    override fun removePc(id: String) {
        prefs.removePc(id)
        if (!prefs.shouldRun()) BridgeService.stop(this) else startBridge()
    }

    // endregion

    // region service and settings

    /**
     * (Re)starts the service so it picks up the current PC list and, being visible, may add the mic FGS type. Does
     * nothing while the user has switched AudioBridge off or no PC is paired.
     */
    private fun startBridge() {
        if (!prefs.shouldRun()) return
        try {
            BridgeService.start(this, fromForeground = true)
        } catch (e: RuntimeException) {
            Log.w(TAG, "could not start bridge service", e)
        }
    }

    /** The global switch: off really stops the service (connections, audio, notification); pairings stay. */
    override fun setServiceEnabled(on: Boolean) {
        prefs.setServiceEnabled(on)
        if (on) startBridge() else BridgeService.stop(this)
    }

    override fun setMic(on: Boolean) {
        if (on && !SetupSteps.hasPermission(this, Manifest.permission.RECORD_AUDIO)) {
            requestPermission(Manifest.permission.RECORD_AUDIO)
            return
        }
        prefs.setMicEnabled(on)
        startBridge()
    }

    override fun setMutedPcs(ids: Set<String>) {
        prefs.setMutedPcs(ids)
        startBridge()
    }

    /** The service observes the settings and applies them right away. */
    override fun setHeadset(settings: HeadsetSettings) = prefs.setHeadset(settings)

    // endregion

    // region setup steps and permissions

    override fun runSetup(step: String): Boolean {
        when (step) {
            SetupSteps.NOTIFICATIONS ->
                // Before Android 13 there is nothing to ask for.
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    requestPermission(Manifest.permission.POST_NOTIFICATIONS)
                }
            SetupSteps.MICROPHONE -> requestPermission(Manifest.permission.RECORD_AUDIO)
            SetupSteps.BATTERY -> return openBatteryExemption()
            // Whether it was switched on cannot be read: opening the settings counts as done.
            SetupSteps.AUTOSTART -> return openAutostartSettings().also { if (it) prefs.setAutostartDone(true) }
            else -> return false
        }
        return true
    }

    private fun requestPermission(permission: String) = requestPermissions(arrayOf(permission), PERMISSION_REQUEST)

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        // An empty result means that the dialog was interrupted, not answered.
        val permission = permissions.firstOrNull() ?: return
        if (requestCode != PERMISSION_REQUEST) return
        val granted = grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED
        val mic = permission == Manifest.permission.RECORD_AUDIO
        if (mic) prefs.setMicEnabled(granted)
        if (granted || mic) startBridge()
        UiFacts.refresh()
        if (granted) return
        if (mic) showMessage(getString(R.string.mic_permission_denied))
        // Denied for good: Android shows no dialog any more, only the settings page helps.
        if (!shouldShowRequestPermissionRationale(permission)) {
            if (mic) openAppDetails() else openNotificationSettings()
        }
    }

    // A connected-device bridge that must stay reachable in the background is an accepted use case.
    @SuppressLint("BatteryLife")
    private fun openBatteryExemption(): Boolean =
        tryStart(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, "package:$packageName".toUri())) ||
            tryStart(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))

    private fun openAutostartSettings(): Boolean = tryStart(
        Intent().setComponent(
            ComponentName(
                "com.miui.securitycenter",
                "com.miui.permcenter.autostart.AutoStartManagementActivity",
            ),
        ),
    ) || openAppDetails()

    private fun openAppDetails(): Boolean =
        tryStart(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:$packageName".toUri()))

    private fun openNotificationSettings(): Boolean = tryStart(
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName),
    ) || openAppDetails()

    private fun tryStart(intent: Intent): Boolean = try {
        startActivity(intent)
        true
    } catch (e: ActivityNotFoundException) {
        Log.w(TAG, "no activity for ${intent.action}", e)
        false
    } catch (e: SecurityException) {
        Log.w(TAG, "not allowed to open ${intent.action}", e)
        false
    }

    // endregion

    private fun showMessage(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

    companion object {
        private const val TAG = "AudioBridge"
        private const val PERMISSION_REQUEST = 1

        /** Opened from the notification when the mic is requested but RECORD_AUDIO is not granted yet. */
        const val ACTION_REQUEST_MIC = "app.audiobridge.action.REQUEST_MIC"
    }
}
