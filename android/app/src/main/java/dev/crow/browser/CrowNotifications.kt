package dev.crow.browser

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import org.mozilla.geckoview.WebNotification
import org.mozilla.geckoview.WebNotificationDelegate
import java.util.Collections

/**
 * System notifications raised by Crow: unsafe-site alerts and web notifications
 * requested by sites through GeckoView's notification delegate. A site must
 * still pass Crow's Notifications site permission before Gecko asks to show one.
 */
object CrowNotifications {
    private const val CHANNEL_SAFETY = "crow_safety"
    private const val CHANNEL_WEB = "crow_web_notifications"
    private const val ACTION_CLICK = "dev.crow.browser.NOTIFICATION_CLICK"
    private const val ACTION_DISMISS = "dev.crow.browser.NOTIFICATION_DISMISS"
    private const val EXTRA_KEY = "key"

    private val live = Collections.synchronizedMap(HashMap<String, WebNotification>())
    @Volatile private var appContext: Context? = null
    @Volatile private var installed = false

    fun install(context: Context) {
        val app = context.applicationContext
        appContext = app
        if (installed) return
        installed = true
        try {
            CrowRuntime.get(app).webNotificationDelegate = object : WebNotificationDelegate {
                override fun onShowNotification(notification: WebNotification) {
                    handleShow(notification)
                }

                override fun onCloseNotification(notification: WebNotification) {
                    handleClose(notification)
                }
            }
        } catch (_: Exception) {
        }
    }

    private fun canNotify(context: Context): Boolean =
        Build.VERSION.SDK_INT < 33 ||
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun keyFor(notification: WebNotification): String =
        "${notification.origin}|${notification.tag}|${notification.title}|${notification.source}|${notification.text}"

    private fun handleShow(notification: WebNotification) {
        val context = appContext ?: return
        if (!canNotify(context)) {
            runCatching { notification.dismiss() }
            return
        }
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        ensureChannels(context, manager)
        val key = keyFor(notification)
        live[key] = notification
        val id = key.hashCode()
        val origin = notification.origin.orEmpty()
        val host = runCatching { Uri.parse(origin).host }.getOrNull()
            ?: origin.ifBlank { "Site" }
        val title = notification.title.orEmpty().ifBlank { host }
        val text = notification.text.orEmpty()
        val builder = Notification.Builder(context, CHANNEL_WEB)
            .setSmallIcon(R.drawable.ic_browser_close)
            .setContentTitle(title)
            .setAutoCancel(true)
            .setContentIntent(broadcast(context, ACTION_CLICK, key, 1))
            .setDeleteIntent(broadcast(context, ACTION_DISMISS, key, 2))
        if (text.isNotBlank()) {
            builder.setContentText(text)
            builder.setStyle(Notification.BigTextStyle().bigText(text))
        }
        try {
            manager.notify(id, builder.build())
            notification.show()
        } catch (_: Exception) {
            live.remove(key)
        }
    }

    private fun handleClose(notification: WebNotification) {
        val context = appContext ?: return
        val key = keyFor(notification)
        live.remove(key)
        runCatching {
            context.getSystemService(NotificationManager::class.java)?.cancel(key.hashCode())
        }
    }

    internal fun handleClick(key: String) {
        val notification = live.remove(key) ?: return
        runCatching { notification.click() }
    }

    internal fun handleDismiss(key: String) {
        val notification = live.remove(key) ?: return
        runCatching { notification.dismiss() }
    }

    private fun broadcast(context: Context, action: String, key: String, requestCode: Int): PendingIntent {
        val intent = Intent(context, CrowNotificationReceiver::class.java).apply {
            this.action = action
            putExtra(EXTRA_KEY, key)
        }
        return PendingIntent.getBroadcast(
            context,
            requestCode xor key.hashCode(),
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    /** Safe Browsing alert, sent when the user enabled unsafe-site alerts. */
    fun notifyUnsafe(context: Context, hostOrUrl: String) {
        if (!canNotify(context)) return
        val app = context.applicationContext
        val manager = app.getSystemService(NotificationManager::class.java) ?: return
        ensureChannels(app, manager)
        val host = runCatching { Uri.parse(hostOrUrl).host ?: hostOrUrl }.getOrNull() ?: hostOrUrl
        val body = app.getString(R.string.unsafe_site_body, host)
        val launch = app.packageManager.getLaunchIntentForPackage(app.packageName)
        val pending = launch?.let {
            PendingIntent.getActivity(
                app,
                0,
                it,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        }
        val notification = Notification.Builder(app, CHANNEL_SAFETY)
            .setSmallIcon(R.drawable.ic_browser_close)
            .setContentTitle(app.getString(R.string.unsafe_site_title))
            .setContentText(body)
            .setStyle(Notification.BigTextStyle().bigText(body))
            .setAutoCancel(true)
            .apply { if (pending != null) setContentIntent(pending) }
            .build()
        runCatching { manager.notify(host.hashCode(), notification) }
    }

    private fun ensureChannels(context: Context, manager: NotificationManager) {
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_SAFETY, context.getString(R.string.safety_channel), NotificationManager.IMPORTANCE_DEFAULT),
        )
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_WEB, context.getString(R.string.web_notifications_channel), NotificationManager.IMPORTANCE_DEFAULT),
        )
    }
}

/** Handles click and dismiss actions on web notifications without opening the app first. */
class CrowNotificationReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val key = intent.getStringExtra("key") ?: return
        when (intent.action) {
            "dev.crow.browser.NOTIFICATION_CLICK" -> {
                CrowNotifications.handleClick(key)
                val launch = context.packageManager.getLaunchIntentForPackage(context.packageName)?.apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                }
                if (launch != null) runCatching { context.startActivity(launch) }
            }
            "dev.crow.browser.NOTIFICATION_DISMISS" -> CrowNotifications.handleDismiss(key)
        }
    }
}
