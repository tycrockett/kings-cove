// Native iOS StoreKit 2 bridge compiled into the iOS binary by `app/build.rs`.
// Exposes C-ABI entry points (`@_cdecl`) called from `app/src/iap.rs`.
//
// Transactions are intentionally NOT finished until the King's Cove server
// verifies the signed JWS and grants the account entitlement; Rust then calls
// `kc_apple_iap_finish(transactionId)`.

import Foundation
import StoreKit

private typealias CompleteCallback = @convention(c) (UInt64, Bool, UnsafePointer<CChar>?) -> Void

private actor TransactionVault {
    static let shared = TransactionVault()
    private var pending: [UInt64: StoreKit.Transaction] = [:]

    func store(_ tx: StoreKit.Transaction) {
        pending[tx.id] = tx
    }

    func finish(id: UInt64) async {
        if let tx = pending.removeValue(forKey: id) {
            await tx.finish()
        }
    }
}

private func respond(_ cb: CompleteCallback, reqId: UInt64, ok: Bool, payload: String) {
    payload.withCString { cstr in
        cb(reqId, ok, cstr)
    }
}

private func jsonString(_ object: Any) -> String {
    guard let data = try? JSONSerialization.data(withJSONObject: object, options: []),
          let str = String(data: data, encoding: .utf8)
    else {
        return "{}"
    }
    return str
}

/// Fetches the localized display price (e.g. "$4.99") for `productId`.
@_cdecl("kc_apple_iap_fetch_price")
public func kc_apple_iap_fetch_price(
    _ reqId: UInt64,
    _ productIdPtr: UnsafePointer<CChar>,
    _ callback: @escaping @convention(c) (UInt64, Bool, UnsafePointer<CChar>?) -> Void
) {
    let productId = String(cString: productIdPtr)
    Task {
        do {
            let products = try await Product.products(for: [productId])
            guard let product = products.first else {
                respond(callback, reqId: reqId, ok: false, payload: "Product not found in App Store")
                return
            }
            respond(callback, reqId: reqId, ok: true, payload: product.displayPrice)
        } catch {
            respond(callback, reqId: reqId, ok: false, payload: error.localizedDescription)
        }
    }
}

/// Launches the native Apple StoreKit 2 purchase sheet for `productId`.
/// Returns JSON: `{ "signed_transaction": "<jws>", "product_id": "...", "transaction_id": 123 }`.
@_cdecl("kc_apple_iap_purchase")
public func kc_apple_iap_purchase(
    _ reqId: UInt64,
    _ productIdPtr: UnsafePointer<CChar>,
    _ callback: @escaping @convention(c) (UInt64, Bool, UnsafePointer<CChar>?) -> Void
) {
    let productId = String(cString: productIdPtr)
    Task {
        do {
            let products = try await Product.products(for: [productId])
            guard let product = products.first else {
                respond(callback, reqId: reqId, ok: false, payload: "Host unlock product is not available in the App Store yet.")
                return
            }
            let result = try await product.purchase()
            switch result {
            case .success(let verification):
                let jws = verification.jwsRepresentation
                switch verification {
                case .verified(let tx):
                    await TransactionVault.shared.store(tx)
                    let payload = jsonString([
                        "signed_transaction": jws,
                        "product_id": tx.productID,
                        "transaction_id": tx.id,
                    ])
                    respond(callback, reqId: reqId, ok: true, payload: payload)
                case .unverified(_, let err):
                    respond(callback, reqId: reqId, ok: false, payload: "Apple could not verify this purchase: \(err.localizedDescription)")
                }
            case .userCancelled:
                respond(callback, reqId: reqId, ok: false, payload: "Purchase canceled")
            case .pending:
                respond(callback, reqId: reqId, ok: false, payload: "Purchase is pending approval. Tap Restore Purchases once approved.")
            @unknown default:
                respond(callback, reqId: reqId, ok: false, payload: "Unknown purchase state")
            }
        } catch {
            respond(callback, reqId: reqId, ok: false, payload: error.localizedDescription)
        }
    }
}

/// Syncs with the App Store and returns all current signed entitlement JWS strings as a JSON array.
@_cdecl("kc_apple_iap_restore")
public func kc_apple_iap_restore(
    _ reqId: UInt64,
    _ productIdPtr: UnsafePointer<CChar>,
    _ callback: @escaping @convention(c) (UInt64, Bool, UnsafePointer<CChar>?) -> Void
) {
    let productId = String(cString: productIdPtr)
    Task {
        do {
            try await AppStore.sync()
            var signed: [String] = []
            for await entitlement in StoreKit.Transaction.currentEntitlements {
                if case .verified(let tx) = entitlement, tx.productID == productId {
                    signed.append(entitlement.jwsRepresentation)
                }
            }
            respond(callback, reqId: reqId, ok: true, payload: jsonString(signed))
        } catch {
            respond(callback, reqId: reqId, ok: false, payload: error.localizedDescription)
        }
    }
}

/// Finishes a StoreKit 2 transaction after the server confirms the entitlement.
@_cdecl("kc_apple_iap_finish")
public func kc_apple_iap_finish(_ transactionId: UInt64) {
    Task {
        await TransactionVault.shared.finish(id: transactionId)
    }
}
