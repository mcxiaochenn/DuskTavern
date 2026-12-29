package top.mcxiaochen.dusktavern

import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.util.Log
import androidx.core.content.FileProvider
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File

class MainActivity : FlutterActivity() {
    companion object {
        private const val TAG = "DuskMainActivity"
        private const val LAUNCHER_DARK_CLASS = "top.mcxiaochen.dusktavern.LauncherDark"
        private const val LAUNCHER_LIGHT_CLASS = "top.mcxiaochen.dusktavern.LauncherLight"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ensureLauncherIconConsistent()
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)

        MethodChannel(
            flutterEngine.dartExecutor.binaryMessenger,
            "top.mcxiaochen.dusktavern/platform",
        ).setMethodCallHandler { call, result ->
            try {
                when (call.method) {
                    "getDeviceInfo" -> {
                        result.success(
                            mapOf(
                                "deviceModel" to resolveDeviceModel(),
                                "osVersion" to (Build.VERSION.RELEASE ?: ""),
                                "osBuild" to resolveOsBuild(),
                            ),
                        )
                    }

                    "openExternalUrl" -> {
                        val rawUrl = (call.argument<Any>("url") as? String)?.trim().orEmpty()
                        val uri = Uri.parse(rawUrl)
                        val scheme = uri.scheme?.lowercase()
                        if ((scheme != "https" && scheme != "http") || uri.host.isNullOrBlank()) {
                            result.success(false)
                            return@setMethodCallHandler
                        }
                        try {
                            val intent = Intent(Intent.ACTION_VIEW, uri).apply {
                                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            }
                            startActivity(intent)
                            result.success(true)
                        } catch (_: ActivityNotFoundException) {
                            result.success(false)
                        } catch (_: SecurityException) {
                            result.success(false)
                        }
                    }

                    "getLauncherIcon" -> {
                        result.success(getCurrentLauncherIcon())
                    }

                    "setLauncherIcon" -> {
                        val variant = (call.argument<Any>("variant") as? String)?.trim().orEmpty()
                        result.success(setLauncherIconVariant(variant))
                    }

                    "canInstallPackages" -> {
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                            result.success(packageManager.canRequestPackageInstalls())
                        } else {
                            result.success(true)
                        }
                    }

                    "openInstallPermissionSettings" -> {
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                            try {
                                val intent = Intent(
                                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                                    Uri.parse("package:$packageName"),
                                ).apply {
                                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                }
                                startActivity(intent)
                                result.success(true)
                            } catch (t: Throwable) {
                                Log.w(TAG, "Failed to open install permission settings", t)
                                result.success(false)
                            }
                        } else {
                            result.success(true)
                        }
                    }

                    "installApk" -> {
                        val apkPath = (call.argument<Any>("path") as? String)?.trim().orEmpty()
                        result.success(launchApkInstaller(apkPath))
                    }

                    "getNetworkTransport" -> {
                        result.success(resolveNetworkTransport())
                    }

                    else -> result.notImplemented()
                }
            } catch (t: Throwable) {
                Log.w(TAG, "Platform channel call '${call.method}' failed", t)
                result.error("PLATFORM_ERROR", "Native platform call failed", null)
            }
        }
    }

    private fun ensureLauncherIconConsistent() {
        try {
            val darkComp = ComponentName(this, LAUNCHER_DARK_CLASS)
            val lightComp = ComponentName(this, LAUNCHER_LIGHT_CLASS)
            val darkState = packageManager.getComponentEnabledSetting(darkComp)
            val lightState = packageManager.getComponentEnabledSetting(lightComp)
            val darkActive =
                darkState == PackageManager.COMPONENT_ENABLED_STATE_ENABLED ||
                    darkState == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
            val lightActive = lightState == PackageManager.COMPONENT_ENABLED_STATE_ENABLED
            if (!darkActive && !lightActive) {
                packageManager.setComponentEnabledSetting(
                    darkComp,
                    PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
                    PackageManager.DONT_KILL_APP,
                )
            }
        } catch (t: Throwable) {
            Log.w(TAG, "Failed to verify launcher icon alias consistency", t)
        }
    }

    private fun getCurrentLauncherIcon(): String {
        return try {
            val lightComp = ComponentName(this, LAUNCHER_LIGHT_CLASS)
            val state = packageManager.getComponentEnabledSetting(lightComp)
            if (state == PackageManager.COMPONENT_ENABLED_STATE_ENABLED) "light" else "dark"
        } catch (t: Throwable) {
            Log.w(TAG, "Failed to read current launcher icon", t)
            "dark"
        }
    }

    private fun setLauncherIconVariant(variant: String): Boolean {
        if (variant != "dark" && variant != "light") return false
        return try {
            val darkComp = ComponentName(this, LAUNCHER_DARK_CLASS)
            val lightComp = ComponentName(this, LAUNCHER_LIGHT_CLASS)
            val targetComp = if (variant == "dark") darkComp else lightComp
            val otherComp = if (variant == "dark") lightComp else darkComp

            val targetState = packageManager.getComponentEnabledSetting(targetComp)
            val otherState = packageManager.getComponentEnabledSetting(otherComp)
            val targetAlreadyEnabled =
                targetState == PackageManager.COMPONENT_ENABLED_STATE_ENABLED ||
                    (variant == "dark" && targetState == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT)
            val otherAlreadyDisabled =
                otherState == PackageManager.COMPONENT_ENABLED_STATE_DISABLED ||
                    (variant == "dark" && otherState == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT)
            if (targetAlreadyEnabled && otherAlreadyDisabled) {
                return true
            }

            // Always ENABLE the target launcher alias FIRST so the app never enters
            // a state with zero active MAIN/LAUNCHER entry points if the OS kills the process.
            packageManager.setComponentEnabledSetting(
                targetComp,
                PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
                PackageManager.DONT_KILL_APP,
            )
            packageManager.setComponentEnabledSetting(
                otherComp,
                PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP,
            )
            true
        } catch (t: Throwable) {
            Log.w(TAG, "Failed to switch launcher icon to $variant", t)
            false
        }
    }

    private fun launchApkInstaller(apkPath: String): Boolean {
        if (apkPath.isEmpty()) return false
        return try {
            val updatesRoot = File(filesDir, "local/updates").canonicalFile
            val apkFile = File(apkPath).canonicalFile
            val allowedPrefix = updatesRoot.path + File.separator
            if (!apkFile.path.startsWith(allowedPrefix) ||
                !apkFile.isFile ||
                !apkFile.name.endsWith(".apk", ignoreCase = true)
            ) {
                Log.w(TAG, "Rejected APK install outside local/updates/")
                return false
            }
            val uri = FileProvider.getUriForFile(this, "$packageName.updates", apkFile)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            startActivity(intent)
            true
        } catch (t: Throwable) {
            Log.w(TAG, "Failed to launch APK installer", t)
            false
        }
    }

    private fun resolveNetworkTransport(): String {
        return try {
            val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
                ?: return "unknown"
            val network = cm.activeNetwork ?: return "none"
            val caps = cm.getNetworkCapabilities(network) ?: return "none"
            when {
                caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
                else -> "other"
            }
        } catch (_: Throwable) {
            "unknown"
        }
    }

    private fun resolveDeviceModel(): String {
        val marketName = readSystemProperty("ro.product.marketname")
            .ifEmpty { readSystemProperty("ro.product.odm.marketname") }
            .ifEmpty { readSystemProperty("ro.product.vendor.marketname") }
        if (marketName.isNotEmpty()) {
            return marketName
        }
        val brand = Build.BRAND?.trim().orEmpty()
        val model = Build.MODEL?.trim().orEmpty()
        if (model.isEmpty()) return brand.ifEmpty { "Android" }
        if (brand.isEmpty() || model.startsWith(brand, ignoreCase = true)) {
            return model
        }
        val capitalizedBrand = brand.replaceFirstChar { it.uppercaseChar() }
        return "$capitalizedBrand $model"
    }

    private fun resolveOsBuild(): String {
        val miOs = readSystemProperty("ro.mi.os.version.name")
        val incremental = Build.VERSION.INCREMENTAL?.trim().orEmpty()
        if (miOs.isNotEmpty()) {
            return if (incremental.isNotEmpty() && !incremental.contains(miOs, ignoreCase = true)) {
                "$miOs ($incremental)"
            } else {
                incremental.ifEmpty { miOs }
            }
        }
        return Build.DISPLAY?.trim().orEmpty().ifEmpty { incremental }
    }

    private fun readSystemProperty(key: String): String {
        return try {
            val clazz = Class.forName("android.os.SystemProperties")
            val getMethod = clazz.getMethod("get", String::class.java, String::class.java)
            (getMethod.invoke(null, key, "") as? String)?.trim().orEmpty()
        } catch (_: Throwable) {
            ""
        }
    }
}
