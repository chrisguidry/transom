package sh.transom.notifications

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import sh.transom.TransomApplication
import sh.transom.delivery.Delivery

/**
 * Starts the background connection when the phone boots and after the app is updated, which ends
 * the app's process and its service with it, while the app is signed in and delivers by the direct
 * connection. Android lets an app start a foreground service from these broadcasts.
 *
 * However the phone delivers, it begins to notify now of whatever the app has learned to notify of
 * since it was updated, so on a phone that FCM wakes, the first thing it is woken for is news.
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action !in STARTS) return
        val app = context.applicationContext as TransomApplication
        val account = app.account() ?: return
        // The process may be stopped as soon as the receiver returns, so it holds the broadcast
        // open.
        val pending = goAsync()
        account.background { account.notifier.begin() }.invokeOnCompletion { pending.finish() }
        if (app.delivery() == Delivery.Connection) ConnectionService.start(context)
    }
}

private val STARTS = setOf(Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED)
