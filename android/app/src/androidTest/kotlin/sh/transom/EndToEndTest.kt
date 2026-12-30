package sh.transom

import android.Manifest
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.graphics.Point
import android.graphics.Rect
import android.os.ParcelFileDescriptor
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import java.io.ByteArrayOutputStream
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Test
import sh.transom.delivery.Delivery
import sh.transom.settings.Preferences

/**
 * The whole path a person takes, on a phone: they sign in through the Custom Tab, leave the app,
 * and answer a question from its notification, and the asker sees their choice on the server. Then
 * they ask something back from the app, and the answer reaches them as a notification.
 *
 * It runs on an emulator against the servers `end-to-end.sh` starts, never under `./gradlew check`.
 */
class EndToEndTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private val context: Context = instrumentation.targetContext
    private val host = HostServer()

    @Test
    fun aQuestionIsAnsweredFromItsNotificationAndAnotherIsAsked() {
        val asker = host.tokenFor("asker")
        host.accept(PERSON, host.tokenFor(PERSON), asker)
        prepare()

        signIn()
        leave()

        val id =
            host.send(
                asker,
                PERSON,
                """{"summary": "Deploy?", "choices": [
                    {"label": "Deploy now", "id": "deploy"}, {"label": "Hold", "id": "hold"}]}""",
            )
        await("the question's notification") { notifications().any { it.tag == id } }
        inTheShade(By.text("Deploy now")).click()

        await("the server to have the reply") {
            val exchange = host.exchange(id, asker)
            val reply = exchange["reply"] as? JsonObject
            exchange.getValue("state").jsonPrimitive.content == "replied" &&
                reply?.getValue("choice")?.jsonPrimitive?.content == "deploy"
        }
        await("the notification to clear") { notifications().none { it.tag == id } }

        shell("cmd statusbar collapse")
        val asked = ask("@asker", "What changed overnight?", asker)
        leave()
        host.reply(asked, asker, "Two **fixes**.")
        await("the answer's notification") { notifications().any { it.tag == asked } }
        inTheShade(By.text("Two fixes.")).click()
        awaitObject(By.pkg(context.packageName).text("What changed overnight?"))
        awaitObject(By.pkg(context.packageName).text("Two fixes."))
        await("the answer's notification to clear") { notifications().none { it.tag == asked } }
    }

    /**
     * Writes [text] in the app to the contact shown as [to], whose token is [token], and returns
     * the id of the exchange that they find in their list.
     */
    private fun ask(to: String, text: String, token: String): String {
        launch()
        tap("New message")
        tap(to)
        // Compose puts a box's label on a child of the node that takes the text.
        awaitObject(By.clazz("android.widget.EditText").hasChild(By.desc("Message"))).text = text
        press("Send")
        var id: String? = null
        await("$to to have the message") {
            id = host.question(to, token, from = "@$PERSON")
            id != null
        }
        return checkNotNull(id)
    }

    /** Closes the shade, which would otherwise cover the app in the next run on this emulator. */
    @After
    fun closeTheShade() {
        shell("cmd statusbar collapse")
    }

    /**
     * Approves the app's App Link, which Android cannot verify for a build signed with a key that
     * transom.sh does not name, and grants what the app would ask for, so no dialog stands between
     * the steps. A shade left open by anything before would cover the app, so it closes first.
     *
     * The app delivers through the direct connection, which CI's build always does, since it has no
     * Firebase project. A build with one would otherwise choose Google Play services, and the test
     * would then wait on FCM and transom.sh's wake-up gateway rather than on the servers
     * `end-to-end.sh` runs.
     *
     * A tap from UI Automator is a touch down and a touch up, and on a busy emulator the up can
     * arrive more than the default 400 milliseconds after the down. Chrome then takes the tap on
     * the issuer's link as a long press and opens the link's menu rather than following it, so the
     * test raises the long-press timeout to [LONG_PRESS_MS].
     */
    private fun prepare() {
        shell("settings put secure long_press_timeout $LONG_PRESS_MS")
        closeErrorDialogs()
        shell("cmd statusbar collapse")
        Preferences(context).delivery = Delivery.Connection
        shell(
            "pm set-app-links-user-selection --user 0 --package ${context.packageName} true $HOST",
        )
        instrumentation.uiAutomation.grantRuntimePermission(
            context.packageName,
            Manifest.permission.POST_NOTIFICATIONS,
        )
    }

    /**
     * Keeps the system's error dialogs off the screen. An emulator that has just booted cold can
     * leave System UI too busy to answer, and Android then puts "System UI isn't responding" over
     * every app, where it stays until someone taps a button. UI Automator sees no window below the
     * dialog, so the test would find nothing of the app's. With `hide_error_dialogs` set, Android
     * closes an app that stops answering or crashes rather than asking, so no dialog can appear
     * once it is set, and the test closes any dialog that was already up.
     */
    private fun closeErrorDialogs() {
        shell("settings put global hide_error_dialogs 1")
        while (true) {
            val close = device.findObject(ERROR_DIALOG_CLOSE) ?: break
            close.click()
            check(device.wait(Until.gone(ERROR_DIALOG_CLOSE), WAIT_MS) == true) {
                "an error dialog stayed open for ${WAIT_MS / 1000} seconds. The screen:\n${screen()}"
            }
        }
    }

    /**
     * Signs in as the person would: the server's address and Continue, then the issuer's link on
     * transom's page in the Custom Tab. The test issuer signs its default person in at once, and
     * transom sends the Custom Tab to the App Link, which brings the app back to its inbox.
     */
    private fun signIn() {
        launch()
        awaitObject(By.clazz("android.widget.EditText")).text = host.url
        press("Continue")
        press("Continue with Test issuer")
        awaitObject(By.pkg(context.packageName).text("@$PERSON"))
    }

    /** Opens the app at its first screen. */
    private fun launch() {
        val launch =
            checkNotNull(context.packageManager.getLaunchIntentForPackage(context.packageName))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
        context.startActivity(launch)
    }

    /** Does a [tap] on what shows [text], and goes on once it is gone from the screen. */
    private fun press(text: String) {
        tap(text)
        check(device.wait(Until.gone(By.text(text)), WAIT_MS) == true) {
            "$text was still on screen ${WAIT_MS / 1000} seconds after its tap. " +
                "The screen:\n${screen()}"
        }
    }

    /**
     * Taps what shows [text] once its window is the one on top where the tap lands. A tap goes to
     * whichever window is on top at its point, and a System UI that restarts, after
     * [closeErrorDialogs] closed it or after Android closed it for not answering, adds its
     * notification shade over the screen for a few seconds as it starts. A tap in those seconds
     * lands on the shade, and the app or the Custom Tab never sees it.
     */
    private fun tap(text: String) {
        awaitObject(By.text(text))
        var point = Point()
        await("$text to be on top of the screen") {
            val node = clickable(text) ?: return@await false
            val bounds = Rect().also(node::getBoundsInScreen)
            point = Point(bounds.centerX(), bounds.centerY())
            onTop(node.windowId, point)
        }
        device.click(point.x, point.y)
    }

    /**
     * The node in any window that shows exactly [text], or the nearest of its ancestors that takes
     * a click, which is where a person taps: a web page's link and a Compose button each put their
     * text in a child of the node that is clickable. It walks each window's tree, as UI Automator
     * does, since Compose answers no search by text. A window that another covers entirely is in no
     * list Android gives accessibility services, so nothing in it is found.
     */
    private fun clickable(text: String): AccessibilityNodeInfo? =
        instrumentation.uiAutomation.windows
            .asSequence()
            .mapNotNull { it.root }
            .flatMap { descendants(it) }
            .filter { it.text?.toString() == text }
            .firstNotNullOfOrNull { node ->
                generateSequence(node) { it.parent }.firstOrNull { it.isClickable }
            }

    /** Whether a tap at [point] reaches the window [windowId], since it is the highest there. */
    private fun onTop(windowId: Int, point: Point): Boolean =
        instrumentation.uiAutomation.windows
            .filter { Rect().also(it::getBoundsInScreen).contains(point.x, point.y) }
            .maxByOrNull { it.layer }
            ?.id == windowId

    private fun descendants(node: AccessibilityNodeInfo): Sequence<AccessibilityNodeInfo> =
        sequence {
            yield(node)
            for (index in 0 until node.childCount) {
                node.getChild(index)?.let { yieldAll(descendants(it)) }
            }
        }

    /**
     * Leaves the app for the launcher, as a person would before the question arrives, and goes on
     * once the app is off the screen. The home key also closes the shade, which [inTheShade] opens
     * again if the close arrives late.
     */
    private fun leave() {
        device.pressHome()
        check(device.wait(Until.gone(By.pkg(context.packageName)), WAIT_MS) == true) {
            "the app was still on screen after ${WAIT_MS / 1000} seconds. The screen:\n${screen()}"
        }
    }

    /**
     * What in the notification shade matches [selector], once the shade is open and has stopped
     * moving, so a tap lands where the object is drawn. The shade opens again each time it shows no
     * match within [SHADE_MS], since something may close it as it opens, such as the home key when
     * its close of the system's dialogs reaches the shade late.
     */
    private fun inTheShade(selector: BySelector): UiObject2 {
        val deadline = System.nanoTime() + WAIT_MS * 1_000_000
        while (System.nanoTime() < deadline) {
            device.openNotification()
            if (device.wait(Until.hasObject(selector), SHADE_MS) == true) {
                device.waitForIdle()
                device.findObject(selector)?.let {
                    return it
                }
            }
        }
        error(
            "the shade showed no $selector in ${WAIT_MS / 1000} seconds. The screen:\n${screen()}",
        )
    }

    private fun notifications() =
        context.getSystemService(NotificationManager::class.java).activeNotifications.toList()

    /**
     * What on screen matches [selector], once something does. A failure carries the screen's
     * hierarchy, since CI's emulator is gone by the time anyone reads it.
     */
    private fun awaitObject(selector: BySelector): UiObject2 =
        checkNotNull(device.wait(Until.findObject(selector), WAIT_MS)) {
            "nothing on screen matched $selector in ${WAIT_MS / 1000} seconds. The screen:\n${screen()}"
        }

    /** The screen's window hierarchy, for a failure's message. */
    private fun screen(): String =
        ByteArrayOutputStream().also { device.dumpWindowHierarchy(it) }.toString()

    private fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).use {
            ParcelFileDescriptor.AutoCloseInputStream(it).bufferedReader().readText()
        }

    private fun await(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + WAIT_MS * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "waited ${WAIT_MS / 1000} seconds for $what" }
            Thread.sleep(200)
        }
    }

    private companion object {
        /** The person the test issuer signs in when the authorization request names no one. */
        const val PERSON = "tester"

        /** The host of the app's App Link, which transom sends the sign-in's code to. */
        const val HOST = "transom.sh"

        const val WAIT_MS = 30_000L

        /** How long a touch must stay down before Android takes it as a long press. */
        const val LONG_PRESS_MS = 3_000

        /** How long the shade has to show what the test looks for before it opens again. */
        const val SHADE_MS = 5_000L

        /** "Close app", the button that the system's crash and not-responding dialogs share. */
        val ERROR_DIALOG_CLOSE: BySelector = By.res("android", "aerr_close")
    }
}
