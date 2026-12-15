package co.bbmedia.jodd

import android.Manifest
import android.app.Activity
import android.app.ForegroundServiceStartNotAllowedException
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * Background AI jobs on Android (docs/superpowers/specs/2026-12-14-background-ai-jobs-design.md
 * §7.2): start and stop [JobsService], post "Your note is ready", read and
 * open the battery optimization setting, and ask for POST_NOTIFICATIONS.
 * Reached only from Rust (`src-tauri/src/jobs/android.rs`); kept from R8 by
 * proguard-rules.pro (gotcha #31).
 *
 * The service's time limit (`onTimeout`, API 35) comes back as the event
 * `serviceTimeout`, which the Rust side listens to.
 */
@TauriPlugin(
  permissions = [
    Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications")
  ]
)
class JobsPlugin(private val activity: Activity) : Plugin(activity) {

  init {
    instance = this
  }

  companion object {
    const val READY_CHANNEL = "jobs-ready"
    private const val READY_ID = 7302

    @Volatile
    private var instance: JobsPlugin? = null

    /** Called by [JobsService.onTimeout]. */
    fun serviceTimedOut() {
      instance?.trigger("serviceTimeout", JSObject())
    }

    /** Opens Jodd as the launcher would: the running task comes to the front. */
    fun openJodd(context: Context, requestCode: Int): PendingIntent {
      val intent = Intent(context, MainActivity::class.java)
        .setAction(Intent.ACTION_MAIN)
        .addCategory(Intent.CATEGORY_LAUNCHER)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      return PendingIntent.getActivity(
        context,
        requestCode,
        intent,
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
      )
    }

    fun ensureChannel(context: Context, id: String, name: String, importance: Int) {
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
      val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
      if (manager.getNotificationChannel(id) == null) {
        manager.createNotificationChannel(NotificationChannel(id, name, importance))
      }
    }
  }

  @Command
  fun startService(invoke: Invoke) {
    val result = JSObject()
    try {
      ContextCompat.startForegroundService(activity, Intent(activity, JobsService::class.java))
      result.put("started", true)
    } catch (e: IllegalStateException) {
      // ForegroundServiceStartNotAllowedException (API 31+) is one: Jodd was
      // not in front. The job runs on without the service.
      val refused = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && e is ForegroundServiceStartNotAllowedException
      android.util.Log.w("JobsPlugin", "startService refused (background start: $refused)", e)
      result.put("started", false)
    } catch (e: SecurityException) {
      android.util.Log.w("JobsPlugin", "startService refused", e)
      result.put("started", false)
    }
    invoke.resolve(result)
  }

  /**
   * A STOP intent to the service, never Context.stopService: a stop that
   * lands before the service has called startForeground is the API 26+
   * "did not then call startForeground" crash. Intents reach onStartCommand
   * in order, and it calls startForeground before it stops (ruling R31).
   * While the service runs, Jodd counts as in front, so the start is allowed
   * from the background; when it does not run there is nothing to stop.
   */
  @Command
  fun stopService(invoke: Invoke) {
    try {
      activity.startService(Intent(activity, JobsService::class.java).setAction(JobsService.ACTION_STOP))
    } catch (e: IllegalStateException) {
      android.util.Log.i("JobsPlugin", "stopService: the service is not running")
    } catch (e: SecurityException) {
      android.util.Log.w("JobsPlugin", "stopService refused", e)
    }
    invoke.resolve()
  }

  /** Never the note's title: the lock screen may show it. */
  @Command
  fun notifyReady(invoke: Invoke) {
    val manager = NotificationManagerCompat.from(activity)
    if (!manager.areNotificationsEnabled()) {
      // Refused or never asked (API 33+): the in-app toast and badge still say it.
      invoke.resolve()
      return
    }
    ensureChannel(activity, READY_CHANNEL, "AI note ready", NotificationManager.IMPORTANCE_DEFAULT)
    val notification = NotificationCompat.Builder(activity, READY_CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_jodd)
      .setContentTitle("Your note is ready")
      .setContentIntent(openJodd(activity, READY_ID))
      .setAutoCancel(true)
      .build()
    try {
      manager.notify(READY_ID, notification)
    } catch (e: SecurityException) {
      android.util.Log.w("JobsPlugin", "notifyReady refused", e)
    }
    invoke.resolve()
  }

  @Command
  fun batteryExempt(invoke: Invoke) {
    val power = activity.getSystemService(Context.POWER_SERVICE) as PowerManager
    val result = JSObject()
    result.put("exempt", power.isIgnoringBatteryOptimizations(activity.packageName))
    invoke.resolve(result)
  }

  /** The system's list. Needs no permission; the direct prompt would need
   *  REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, which Jodd does not declare. */
  @Command
  fun openBatterySettings(invoke: Invoke) {
    try {
      activity.startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
      invoke.resolve()
    } catch (e: ActivityNotFoundException) {
      invoke.reject("Couldn't open the battery settings")
    }
  }

  @Command
  fun requestNotifications(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
      getPermissionState("notifications") == PermissionState.GRANTED
    ) {
      notificationsResult(invoke)
      return
    }
    requestPermissionForAlias("notifications", invoke, "notificationsResult")
  }

  @PermissionCallback
  fun notificationsResult(invoke: Invoke) {
    val result = JSObject()
    result.put(
      "granted",
      Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
        getPermissionState("notifications") == PermissionState.GRANTED
    )
    invoke.resolve(result)
  }
}
