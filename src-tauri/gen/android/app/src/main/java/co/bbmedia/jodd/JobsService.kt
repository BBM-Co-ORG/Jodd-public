package co.bbmedia.jodd

import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat

/**
 * Keeps Jodd's process alive while background AI jobs run
 * (docs/superpowers/specs/2026-12-14-background-ai-jobs-design.md §7.2).
 * It does no work: the jobs run in Rust. Started by [JobsPlugin.startService]
 * on the tap that starts a job, stopped when the queue empties.
 *
 * START_NOT_STICKY: revived without Jodd's Rust side it would be an empty shell.
 *
 * The wake lock is measured, not belt and braces: on the S23 FE the service
 * and the lock held 15 minutes unplugged with the screen off; on the Tab S7
 * only with the battery exemption as well (spec §8.1). It has its own time
 * limit, so a stop that never comes cannot hold the processor for long.
 */
class JobsService : Service() {

  companion object {
    const val RUNNING_CHANNEL = "jobs-running"
    /** Sent by [JobsPlugin.stopService]: the queue is empty. */
    const val ACTION_STOP = "co.bbmedia.jodd.action.STOP_JOBS_SERVICE"
    private const val RUNNING_ID = 7301
    private const val WAKE_LOCK_MS = 60L * 60L * 1000L
  }

  private var wakeLock: PowerManager.WakeLock? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    JobsPlugin.ensureChannel(this, RUNNING_CHANNEL, "AI jobs running", NotificationManager.IMPORTANCE_LOW)
    val notification = NotificationCompat.Builder(this, RUNNING_CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_jodd)
      .setContentTitle("Jodd is working on a note")
      .setContentIntent(JobsPlugin.openJodd(this, RUNNING_ID))
      .setOngoing(true)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .build()
    val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
    try {
      ServiceCompat.startForeground(this, RUNNING_ID, notification, type)
    } catch (e: RuntimeException) {
      // Refused (a background start on API 31+, or the type's limit is used
      // up on API 35+): the jobs run on without the service.
      android.util.Log.w("JobsService", "startForeground refused", e)
      stopSelf()
      return START_NOT_STICKY
    }
    // STOP after startForeground, always: a service started with
    // startForegroundService must call it before it ends, even when the
    // first intent it sees is the stop (ruling R31).
    // stopSelf(startId): a start sent after this stop is not undone by it.
    if (intent?.action == ACTION_STOP) {
      stopSelf(startId)
      return START_NOT_STICKY
    }
    // Each start renews the time limit: a new job is a new tap.
    val lock = wakeLock ?: (getSystemService(POWER_SERVICE) as PowerManager)
      .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "jodd:jobs")
      .also {
        it.setReferenceCounted(false)
        wakeLock = it
      }
    lock.acquire(WAKE_LOCK_MS)
    return START_NOT_STICKY
  }

  /** API 35: the dataSync time limit (6 h per 24) ran out. Jodd marks its
   *  jobs interrupted; the service must stop within seconds. */
  override fun onTimeout(startId: Int, fgsType: Int) {
    JobsPlugin.serviceTimedOut()
    stopSelf()
  }

  override fun onDestroy() {
    wakeLock?.let { if (it.isHeld) it.release() }
    wakeLock = null
    super.onDestroy()
  }
}
