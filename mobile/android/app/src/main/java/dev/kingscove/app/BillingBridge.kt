package dev.kingscove.app

import android.app.Activity
import android.content.Context
import com.android.billingclient.api.AcknowledgePurchaseParams
import com.android.billingclient.api.BillingClient
import com.android.billingclient.api.BillingClientStateListener
import com.android.billingclient.api.BillingFlowParams
import com.android.billingclient.api.BillingResult
import com.android.billingclient.api.ProductDetails
import com.android.billingclient.api.Purchase
import com.android.billingclient.api.PurchasesUpdatedListener
import com.android.billingclient.api.QueryProductDetailsParams
import com.android.billingclient.api.QueryPurchasesParams
import org.json.JSONArray
import org.json.JSONObject
import java.lang.ref.WeakReference

/**
 * Native Google Play Billing v7 bridge called from `app/src/iap.rs` via JNI.
 *
 * Call [attach] from `MainActivity.onCreate` (after loading `libnsh.so`) and
 * [detach] from `MainActivity.onDestroy`.
 */
object BillingBridge : PurchasesUpdatedListener {
    @JvmStatic
    private external fun nativeInit()

    @JvmStatic
    private external fun nativeOnResult(reqId: Long, ok: Boolean, payload: String)

    private var billingClient: BillingClient? = null
    private var activityRef: WeakReference<Activity>? = null
    private var pendingPurchaseReqId: Long? = null
    private var pendingPurchaseProductId: String? = null

    fun attach(activity: Activity) {
        activityRef = WeakReference(activity)
        nativeInit()
        ensureClient(activity.applicationContext)
    }

    fun detach() {
        activityRef = null
        billingClient?.endConnection()
        billingClient = null
    }

    private fun ensureClient(context: Context): BillingClient {
        billingClient?.let { return it }
        val client = BillingClient.newBuilder(context)
            .setListener(this)
            .enablePendingPurchases()
            .build()
        billingClient = client
        return client
    }

    private fun withConnectedClient(
        reqId: Long,
        block: (BillingClient) -> Unit,
    ) {
        val activity = activityRef?.get()
        if (activity == null) {
            nativeOnResult(reqId, false, "Android activity unavailable")
            return
        }
        val client = ensureClient(activity.applicationContext)
        if (client.isReady) {
            block(client)
            return
        }
        client.startConnection(object : BillingClientStateListener {
            override fun onBillingSetupFinished(result: BillingResult) {
                if (result.responseCode == BillingClient.BillingResponseCode.OK) {
                    block(client)
                } else {
                    nativeOnResult(reqId, false, "Google Play Billing unavailable: ${result.debugMessage}")
                }
            }

            override fun onBillingServiceDisconnected() {
                // Next call reconnects automatically.
            }
        })
    }

    private fun queryProduct(
        client: BillingClient,
        productId: String,
        onReady: (ProductDetails?) -> Unit,
    ) {
        val params = QueryProductDetailsParams.newBuilder()
            .setProductList(
                listOf(
                    QueryProductDetailsParams.Product.newBuilder()
                        .setProductId(productId)
                        .setProductType(BillingClient.ProductType.INAPP)
                        .build()
                )
            )
            .build()
        client.queryProductDetailsAsync(params) { result, detailsList ->
            if (result.responseCode == BillingClient.BillingResponseCode.OK) {
                onReady(detailsList.firstOrNull())
            } else {
                onReady(null)
            }
        }
    }

    @JvmStatic
    fun fetchPrice(reqId: Long, productId: String) {
        withConnectedClient(reqId) { client ->
            queryProduct(client, productId) { details ->
                val price = details?.oneTimePurchaseOfferDetails?.formattedPrice
                if (price != null) {
                    nativeOnResult(reqId, true, price)
                } else {
                    nativeOnResult(reqId, false, "Product not found on Google Play")
                }
            }
        }
    }

    @JvmStatic
    fun purchase(reqId: Long, productId: String) {
        val activity = activityRef?.get()
        if (activity == null) {
            nativeOnResult(reqId, false, "Android activity unavailable")
            return
        }
        withConnectedClient(reqId) { client ->
            queryProduct(client, productId) { details ->
                if (details == null) {
                    nativeOnResult(reqId, false, "Host unlock product is not available on Google Play yet.")
                    return@queryProduct
                }
                pendingPurchaseReqId = reqId
                pendingPurchaseProductId = productId
                val flowParams = BillingFlowParams.newBuilder()
                    .setProductDetailsParamsList(
                        listOf(
                            BillingFlowParams.ProductDetailsParams.newBuilder()
                                .setProductDetails(details)
                                .build()
                        )
                    )
                    .build()
                activity.runOnUiThread {
                    val launchResult = client.launchBillingFlow(activity, flowParams)
                    if (launchResult.responseCode != BillingClient.BillingResponseCode.OK) {
                        pendingPurchaseReqId = null
                        pendingPurchaseProductId = null
                        nativeOnResult(reqId, false, "Could not open Google Play checkout: ${launchResult.debugMessage}")
                    }
                }
            }
        }
    }

    @JvmStatic
    fun restore(reqId: Long, productId: String) {
        withConnectedClient(reqId) { client ->
            val params = QueryPurchasesParams.newBuilder()
                .setProductType(BillingClient.ProductType.INAPP)
                .build()
            client.queryPurchasesAsync(params) { result, purchases ->
                if (result.responseCode != BillingClient.BillingResponseCode.OK) {
                    nativeOnResult(reqId, false, "Could not query Google Play purchases: ${result.debugMessage}")
                    return@queryPurchasesAsync
                }
                val arr = JSONArray()
                for (p in purchases) {
                    if (p.purchaseState == Purchase.PurchaseState.PURCHASED && p.products.contains(productId)) {
                        arr.put(purchaseToJson(p, productId))
                    }
                }
                nativeOnResult(reqId, true, arr.toString())
            }
        }
    }

    override fun onPurchasesUpdated(result: BillingResult, purchases: MutableList<Purchase>?) {
        val reqId = pendingPurchaseReqId ?: return
        val productId = pendingPurchaseProductId ?: ""
        pendingPurchaseReqId = null
        pendingPurchaseProductId = null

        when (result.responseCode) {
            BillingClient.BillingResponseCode.OK -> {
                val match = purchases?.firstOrNull { it.products.contains(productId) }
                if (match == null) {
                    nativeOnResult(reqId, false, "Purchase completed without matching product")
                    return
                }
                if (match.purchaseState == Purchase.PurchaseState.PENDING) {
                    nativeOnResult(reqId, false, "Purchase is pending. Tap Restore Purchases once completed.")
                    return
                }
                if (!match.isAcknowledged) {
                    val ack = AcknowledgePurchaseParams.newBuilder()
                        .setPurchaseToken(match.purchaseToken)
                        .build()
                    billingClient?.acknowledgePurchase(ack) { /* Server also acknowledges */ }
                }
                nativeOnResult(reqId, true, purchaseToJson(match, productId).toString())
            }
            BillingClient.BillingResponseCode.USER_CANCELED -> {
                nativeOnResult(reqId, false, "Purchase canceled")
            }
            BillingClient.BillingResponseCode.ITEM_ALREADY_OWNED -> {
                nativeOnResult(reqId, false, "Already purchased on Google Play. Tap Restore Purchases to unlock.")
            }
            else -> {
                nativeOnResult(reqId, false, "Google Play purchase failed: ${result.debugMessage}")
            }
        }
    }

    private fun purchaseToJson(purchase: Purchase, productId: String): JSONObject {
        return JSONObject().apply {
            put("purchase_token", purchase.purchaseToken)
            put("product_id", productId)
            if (!purchase.orderId.isNullOrEmpty()) {
                put("order_id", purchase.orderId)
            }
        }
    }
}
