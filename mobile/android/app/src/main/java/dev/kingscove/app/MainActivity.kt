package dev.kingscove.app

import android.content.Intent
import android.os.Bundle
import androidx.appcompat.app.AppCompatActivity
import com.longbridge.nsh.NshView

/**
 * Android host activity embedding King's Cove via NSH (`nsh.aar` + `libnsh.so`)
 * and wiring Google Play Billing ([BillingBridge]) + deep link intents.
 */
class MainActivity : AppCompatActivity() {
    companion object {
        init {
            System.loadLibrary("nsh")
        }
    }

    private lateinit var nshView: NshView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        BillingBridge.attach(this)
        nshView = NshView(this)
        setContentView(nshView)
        handleDeepLink(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleDeepLink(intent)
    }

    private fun handleDeepLink(intent: Intent?) {
        val url = intent?.dataString ?: return
        nshView.openUrl(url)
    }

    override fun onDestroy() {
        BillingBridge.detach()
        super.onDestroy()
    }
}
