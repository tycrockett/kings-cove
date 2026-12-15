//! Profile modal sheets for email sign-in, hosting privileges, paywall
//! unlock, email gifting, sent-gift management, and founder/admin grants.

use kings_cove_protocol::{GiftStatus, SentGiftView};
use nsh_core::prelude::*;

use crate::{
    TITLE_SERIF, art, field,
    hud::{bold, label},
    iap,
    palette::{self, hex, hexa},
    primary_action, secondary_action, secondary_danger_action,
    sheets::{COMPACT_SHEET_WIDTH, close_icon_btn, sheet_plain},
    sound::{self, Cue},
    state::{AccountModal, AppState, SignInPurpose},
    tertiary_action,
};

/// Modal sheet handling sign-in, 6-digit verification, hosting unlock purchase,
/// and profile / gifting management. Only remounts when `account_modal` changes
/// so text inputs keep focus while typing.
pub fn account_sheet(app: AppState) -> impl IntoElement {
    let open = computed(move || app.account_modal.get() != AccountModal::Closed);
    sheet_plain(open, COMPACT_SHEET_WIDTH, move || app.close_account_modal(), move || match app.account_modal.get() {
        AccountModal::Closed => None,
        AccountModal::SignIn => Some(sign_in_view(app)),
        AccountModal::VerifyCode => Some(verify_code_view(app)),
        AccountModal::Paywall => Some(paywall_view(app)),
        AccountModal::Account => Some(account_view(app)),
    })
}

fn sign_in_view(app: AppState) -> View {
    let email = app.auth_email;
    let purpose = app.sign_in_purpose.get_untracked();
    let (kicker, heading, subtitle, can_back) = match purpose {
        SignInPurpose::Purchase => (
            Some("Step 1 of 2 · Sign in"),
            "Sign in to continue",
            "Verify your email so your host license stays linked to your account. Payment comes next.",
            true,
        ),
        SignInPurpose::Restore => (
            None,
            "Sign in",
            "Enter the email you used to purchase King's Cove to restore hosting.",
            true,
        ),
        SignInPurpose::RestoreIap => (
            None,
            "Restore purchases",
            "Sign in with your email to link your App Store, Google Play, or web purchase.",
            true,
        ),
        SignInPurpose::RedeemGift => (
            None,
            "Redeem a gift",
            "Sign in with the email your gift was sent to. Hosting unlocks automatically.",
            true,
        ),
        SignInPurpose::Account => (
            None,
            "Sign in with email",
            "Sign in to manage your account, unlock hosting, or claim a gift.",
            false,
        ),
    };
    view()
        .gap(px(14.0))
        .child(kicker.map(|k| bold(k, 12.0, palette::TABLE)))
        .child(bold(heading, 22.0, palette::INK))
        .child(label(subtitle, 13.0, palette::MUTED))
        .child(view().gap(px(6.0)).child(label("Email address", 12.0, palette::MUTED)).child(field("you@example.com", email)))
        .child(dynamic(move || {
            let ok = !email.get().trim().is_empty() && !app.busy.get();
            Some(primary_action("Send 6-digit code", ok, move || app.start_sign_in()))
        }))
        .child(
            if can_back {
                tertiary_action("Back", false, move || app.account_modal.set(AccountModal::Paywall))
            } else {
                tertiary_action("Cancel", false, move || app.close_account_modal())
            }
            .self_center(),
        )
}

fn verify_code_view(app: AppState) -> View {
    let code = app.auth_code;
    let email_text = app.auth_email.get_untracked();
    let is_purchase = app.sign_in_purpose.get_untracked() == SignInPurpose::Purchase;
    let cta = if is_purchase { "Verify & continue to checkout" } else { "Verify & sign in" };
    view()
        .gap(px(14.0))
        .child(is_purchase.then(|| bold("Step 1 of 2 · Verify email", 12.0, palette::TABLE)))
        .child(bold("Enter your code", 22.0, palette::INK))
        .child(label(format!("We emailed a 6-digit code to {email_text}."), 13.0, palette::MUTED))
        .child(view().gap(px(6.0)).child(label("6-digit code", 12.0, palette::MUTED)).child(field("123456", code)))
        .child(dynamic(move || {
            let digits = code.get().chars().filter(|c| c.is_ascii_digit()).count();
            let ok = digits == 6 && !app.busy.get();
            Some(primary_action(cta, ok, move || app.verify_sign_in()))
        }))
        .child(dynamic(move || {
            let busy = app.busy.get();
            Some(
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .child(view().flex_1().child(secondary_action("Resend code", false, !busy, move || {
                        app.start_sign_in()
                    })))
                    .child(view().flex_1().child(secondary_action("Change email", false, !busy, move || {
                        app.account_modal.set(AccountModal::SignIn)
                    }))),
            )
        }))
}

fn benefit_row(text_: &'static str) -> View {
    let check_color = palette::shade(palette::GOLD, 0.7);
    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(canvas(move || art::check_icon(Painter::new(), 15.0, check_color)).size(px(15.0)))
        .child(label(text_, 14.0, palette::INK))
}

fn paywall_view(app: AppState) -> View {
    const BENEFITS: [&str; 4] = [
        "Host unlimited matches",
        "Play against bots",
        "Create tournaments",
        "Friends always join for free",
    ];
    let benefits = view().gap(px(8.0)).self_center().child(BENEFITS.into_iter().map(benefit_row).collect::<Vec<_>>());

    view()
        .gap(px(18.0))
        .items_center()
        .pt(px(8.0))
        .pb(px(4.0))
        // Subtle close icon in the upper-right corner.
        .child(
            view()
                .absolute()
                .top(px(-6.0))
                .right(px(-6.0))
                .child(close_icon_btn("close-paywall-button", move || app.close_account_modal())),
        )
        // Crown, title, and subtitle.
        .child(
            view()
                .items_center()
                .gap(px(6.0))
                .child(canvas(move || art::crown_icon(Painter::new(), 40.0, 28.0)).w(px(40.0)).h(px(28.0)))
                .child(
                    text("Become a Host")
                        .font_family(TITLE_SERIF)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(26.0))
                        .text_color(hex(palette::INK))
                        .text_center(),
                )
                .child(label("Bring your friends to King's Cove.", 14.0, palette::MUTED).text_center()),
        )
        // Prominent price and one-time purchase subtitle.
        .child(
            view()
                .items_center()
                .gap(px(4.0))
                .child(dynamic(move || Some(bold(app.display_price(), 38.0, palette::INK))))
                .child(label("One-time purchase. Yours forever.", 13.0, palette::MUTED).text_center()),
        )
        // Concise benefits checklist.
        .child(benefits)
        // Primary purchase CTA.
        .child(dynamic(move || {
            let busy = app.busy.get();
            let signed_in = app.auth_token.with(Option::is_some);
            let acct = app.account.get();
            let price = app.display_price();
            let purchase_unavailable =
                signed_in && acct.as_ref().is_some_and(|a| !AppState::purchase_enabled_for_account(a));

            let cta_label = if busy && signed_in {
                if iap::billing_mode().is_native_iap() {
                    "Opening store...".to_owned()
                } else {
                    "Opening checkout...".to_owned()
                }
            } else {
                format!("Unlock Hosting · {price}")
            };

            Some(
                view()
                    .w_full()
                    .items_center()
                    .gap(px(8.0))
                    .child(primary_action(cta_label, !busy && !purchase_unavailable, move || {
                        app.begin_host_purchase()
                    }))
                    .child(purchase_unavailable.then(|| {
                        label(
                            if iap::billing_mode().is_native_iap() {
                                "In-app purchases are not enabled yet."
                            } else {
                                "Online checkout is coming soon."
                            },
                            12.0,
                            palette::MUTED,
                        )
                        .text_center()
                    })),
            )
        }))
        // Secondary and tertiary text actions.
        .child(
            view()
                .items_center()
                .gap(px(2.0))
                .child(
                    view()
                        .px(px(12.0))
                        .py(px(6.0))
                        .active(|s| s.opacity(0.6))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.3, 1.0);
                            app.begin_sign_in(SignInPurpose::Restore);
                        })
                        .child(
                            text("Already purchased? Sign in")
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(hex(palette::TABLE)),
                        ),
                )
                .child(iap::billing_mode().is_native_iap().then(|| {
                    tertiary_action("Restore Purchases", false, move || app.restore_store_purchases())
                }))
                .child(tertiary_action("Redeem a gift", false, move || {
                    app.begin_sign_in(SignInPurpose::RedeemGift);
                })),
        )
}

fn account_view(app: AppState) -> View {
    let show_admin = computed(move || app.account.with(|a| a.as_ref().is_some_and(|a| a.is_admin)));

    view()
        .gap(px(14.0))
        .child(bold("Profile", 22.0, palette::INK))
        // Status & self-unlock section (updates when account refreshes, never touches text fields below).
        .child(dynamic(move || {
            let busy = app.busy.get();
            let Some(acct) = app.account.get() else {
                return Some(view().child(label("Loading account…", 13.0, palette::MUTED)));
            };
            let price = app.display_price();
            let can_purchase = AppState::purchase_enabled_for_account(&acct);
            let status_text = if acct.owns_game { "Host unlocked" } else { "Free account" };
            let status_color = if acct.owns_game { palette::GO } else { palette::MUTED };
            let mut section = view().gap(px(10.0)).child(
                view()
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(hex(palette::PAPER_DIM))
                    .gap(px(6.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(bold(acct.email, 14.0, palette::INK))
                            .child(bold(status_text, 12.0, status_color)),
                    )
                    .child(label(
                        if acct.owns_game {
                            "Create unlimited matches, bot games, and tournaments on web and mobile."
                        } else {
                            "Join any room for free, or unlock hosting below."
                        },
                        12.0,
                        palette::MUTED,
                    )),
            );
            if !acct.owns_game {
                if can_purchase {
                    section = section.child(primary_action(
                        format!("Unlock hosting ({price} one-time)"),
                        !busy,
                        move || app.start_self_checkout(),
                    ));
                } else {
                    section = section.child(label(
                        if iap::billing_mode().is_native_iap() {
                            "In-app purchases are not enabled yet."
                        } else {
                            "Online checkout is coming soon."
                        },
                        12.0,
                        palette::MUTED,
                    ));
                }
                if iap::billing_mode().is_native_iap() {
                    section = section.child(secondary_action(
                        "Restore Purchases",
                        false,
                        !busy,
                        move || app.restore_store_purchases(),
                    ));
                }
            }
            Some(section)
        }))
        // Gift form — shown on web/desktop (Stripe checkout); hidden on native iOS/Android
        // builds so mobile store guidelines on external checkout are respected.
        .child((!iap::billing_mode().is_native_iap()).then(|| {
            view()
                .gap(px(10.0))
                .child(divider())
                .child(bold("Gift King's Cove to a friend", 16.0, palette::INK))
                .child(label(
                    "Enter their email. If they don't have an account yet, their copy unlocks automatically the moment they sign in.",
                    12.0,
                    palette::MUTED,
                ))
                .child(field("friend@example.com", app.gift_email))
                .child(field("Optional note (e.g. Let's play!)", app.gift_message))
                .child(dynamic(move || {
                    let busy = app.busy.get();
                    let email_ok = !app.gift_email.get().trim().is_empty();
                    let (checkout_enabled, price) = app.account.with(|a| {
                        a.as_ref()
                            .map(|a| (a.checkout_enabled, a.price_display.clone()))
                            .unwrap_or((false, "$5".to_owned()))
                    });
                    if checkout_enabled {
                        Some(primary_action(format!("Gift copy ({price})"), email_ok && !busy, move || {
                            app.start_gift_checkout()
                        }))
                    } else {
                        Some(view().child(label(
                            "Paid gifting activates once Stripe checkout is live.",
                            12.0,
                            palette::MUTED,
                        )))
                    }
                }))
        }))
        // Sent gifts list.
        .child(dynamic(move || {
            let gifts = app.account.with(|a| a.as_ref().map(|a| a.sent_gifts.clone()).unwrap_or_default());
            if gifts.is_empty() {
                return None;
            }
            let editing_id = app.editing_gift_id.get();
            let mut list = view().gap(px(8.0)).child(divider()).child(bold("Gifts you've sent", 15.0, palette::INK));
            for gift in gifts {
                let is_editing = editing_id.as_deref() == Some(gift.id.as_str());
                list = list.child(sent_gift_row(app, gift, is_editing));
            }
            Some(list)
        }))
        // Founder / Admin grant panel (admins only, stable inputs).
        .child(when(show_admin, move || {
            view()
                .gap(px(10.0))
                .child(divider())
                .child(bold("Founder grant (admin)", 15.0, palette::INK))
                .child(label("Send a complimentary copy directly by email.", 12.0, palette::MUTED))
                .child(field("recipient@example.com", app.admin_email))
                .child(field("Optional note", app.admin_message))
                .child(dynamic(move || {
                    let ok = !app.admin_email.get().trim().is_empty() && !app.busy.get();
                    Some(secondary_action("Grant free copy", false, ok, move || app.admin_grant_copy()))
                }))
        }))
        .child(divider())
        .child(dynamic(move || {
            let busy = app.busy.get();
            Some(
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .child(view().flex_1().child(secondary_action("Refresh", false, !busy, move || {
                        app.refresh_account(false)
                    })))
                    .child(view().flex_1().child(secondary_danger_action("Sign out", !busy, move || {
                        app.sign_out()
                    }))),
            )
        }))
        // Account deletion (required by Apple App Store Guideline 5.1.1(v) and Google Play).
        .child(dynamic(move || {
            let confirming = app.deleting_account.get();
            if !confirming {
                return Some(
                    tertiary_action("Delete account", false, move || {
                        app.delete_confirm_email.set(String::new());
                        app.deleting_account.set(true);
                    })
                    .self_center(),
                );
            }
            Some(
                view()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(hex(palette::PAPER_DIM))
                    .gap(px(8.0))
                    .child(bold("Delete your account?", 14.0, palette::DANGER))
                    .child(label(
                        "This permanently removes your email, sessions, and host license. Type your email to confirm.",
                        12.0,
                        palette::MUTED,
                    ))
                    .child(field("Type your email to confirm", app.delete_confirm_email))
                    .child(dynamic(move || {
                        let busy = app.busy.get();
                        let acct_email =
                            app.account.with(|a| a.as_ref().map(|a| a.email.clone()).unwrap_or_default());
                        let typed = app.delete_confirm_email.get();
                        let matches = !acct_email.is_empty() && typed.trim().eq_ignore_ascii_case(&acct_email);
                        Some(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(view().flex_1().child(secondary_danger_action(
                                    "Confirm delete",
                                    matches && !busy,
                                    move || app.delete_account(),
                                )))
                                .child(view().flex_1().child(secondary_action("Cancel", false, !busy, move || {
                                    app.deleting_account.set(false);
                                    app.delete_confirm_email.set(String::new());
                                }))),
                        )
                    })),
            )
        }))
        .child(tertiary_action("Close", false, move || app.close_account_modal()).self_center())
}

fn sent_gift_row(app: AppState, gift: SentGiftView, is_editing: bool) -> View {
    let (badge_text, badge_bg) = match gift.status {
        GiftStatus::Pending => ("Pending", palette::WARM),
        GiftStatus::Claimed => ("Claimed", palette::GO),
        GiftStatus::Revoked => ("Revoked", palette::DANGER),
    };
    let mut box_view = view()
        .p(px(10.0))
        .rounded(px(10.0))
        .bg(hex(palette::PAPER_DIM))
        .gap(px(6.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(bold(gift.recipient_email.clone(), 13.0, palette::INK))
                .child(
                    view()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(hex(badge_bg))
                        .child(bold(badge_text, 10.0, 0xffffff)),
                ),
        );

    if let Some(msg) = gift.message.as_deref() {
        box_view = box_view.child(label(format!("\"{msg}\""), 11.0, palette::MUTED));
    }

    if gift.status == GiftStatus::Pending {
        if is_editing {
            let gid_save = gift.id.clone();
            box_view = box_view
                .child(field("corrected@example.com", app.editing_gift_email))
                .child(dynamic(move || {
                    let busy = app.busy.get();
                    let gid = gid_save.clone();
                    Some(
                        view()
                            .flex_row()
                            .gap(px(6.0))
                            .child(small_primary_btn("Save", !busy, move || {
                                app.update_gift_recipient(gid.clone(), app.editing_gift_email.get_untracked())
                            }))
                            .child(small_outline_btn("Cancel", true, move || {
                                app.editing_gift_id.set(None);
                            })),
                    )
                }));
        } else {
            let gid_resend = gift.id.clone();
            let gid_edit = gift.id.clone();
            let email_edit = gift.recipient_email.clone();
            box_view = box_view.child(dynamic(move || {
                let busy = app.busy.get();
                let gid_r = gid_resend.clone();
                let gid_e = gid_edit.clone();
                let email_e = email_edit.clone();
                Some(
                    view()
                        .flex_row()
                        .gap(px(6.0))
                        .child(small_outline_btn("Resend email", !busy, move || {
                            app.resend_gift(gid_r.clone())
                        }))
                        .child(small_outline_btn("Edit email", !busy, move || {
                            app.editing_gift_email.set(email_e.clone());
                            app.editing_gift_id.set(Some(gid_e.clone()));
                        })),
                )
            }));
        }
    }
    box_view
}

fn divider() -> View {
    view().h(px(1.0)).bg(hexa(palette::INK, 0.12))
}

fn small_primary_btn(text: &str, enabled: bool, on_press: impl Fn() + 'static) -> View {
    let b = view()
        .px(px(12.0))
        .py(px(7.0))
        .rounded(px(9.0))
        .bg(hex(palette::GOLD))
        .opacity(if enabled { 1.0 } else { 0.45 })
        .child(bold(text, 12.0, palette::INK));
    if enabled { b.active(|s| s.opacity(0.8)).on_press(on_press) } else { b }
}

fn small_outline_btn(text: &str, enabled: bool, on_press: impl Fn() + 'static) -> View {
    let b = view()
        .px(px(12.0))
        .py(px(7.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(hexa(palette::INK, 0.28))
        .opacity(if enabled { 1.0 } else { 0.45 })
        .child(bold(text, 12.0, palette::INK));
    if enabled { b.active(|s| s.opacity(0.75)).on_press(on_press) } else { b }
}
