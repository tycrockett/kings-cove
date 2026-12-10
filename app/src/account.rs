//! Account bar and modal sheets for email sign-in, hosting paywall, email
//! gifting, sent-gift management, and founder/admin grants.

use kings_cove_protocol::{GiftStatus, SentGiftView};
use nsh_core::prelude::*;

use crate::{
    field,
    hud::{bold, label, pill},
    palette::{self, hex, hexa},
    sheets::sheet,
    state::{AccountModal, AppState},
};

/// Compact account status strip shown at the top of the home card.
pub fn account_bar(app: AppState) -> impl IntoElement {
    dynamic(move || {
        let token_present = app.auth_token.with(Option::is_some);
        let acct = app.account.get();
        let row = match (token_present, acct) {
            (false, _) => view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(12.0))
                .bg(hex(palette::PAPER_DIM))
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(bold("Hosting account", 13.0, palette::INK))
                        .child(label("Sign in to host or claim a gift", 11.0, palette::MUTED)),
                )
                .child(small_btn("Sign in", palette::INK, 0xffffff, true, move || app.open_account_modal())),
            (true, None) => view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(12.0))
                .bg(hex(palette::PAPER_DIM))
                .child(label("Checking account…", 12.0, palette::MUTED))
                .child(small_btn("Account", palette::INK, 0xffffff, true, move || app.open_account_modal())),
            (true, Some(a)) => {
                let badge_bg = if a.owns_game { palette::GO } else { palette::WARM };
                let badge_text = if a.owns_game { "Host unlocked" } else { "Free account" };
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(12.0))
                    .bg(hex(palette::PAPER_DIM))
                    .child(
                        view()
                            .flex_1()
                            .gap(px(3.0))
                            .child(bold(a.email, 13.0, palette::INK))
                            .child(
                                view().flex_row().child(
                                    view()
                                        .px(px(7.0))
                                        .py(px(2.0))
                                        .rounded(px(6.0))
                                        .bg(hex(badge_bg))
                                        .child(bold(badge_text, 10.0, 0xffffff)),
                                ),
                            ),
                    )
                    .child(small_btn("Account & Gifts", palette::INK, 0xffffff, true, move || {
                        app.open_account_modal()
                    }))
            }
        };
        Some(row)
    })
}

/// Modal sheet handling sign-in, 6-digit verification, paywall unlock, and
/// email gifting / admin grants. Only remounts when `account_modal` changes so
/// text inputs keep focus while typing.
pub fn account_sheet(app: AppState) -> impl IntoElement {
    let open = computed(move || app.account_modal.get() != AccountModal::Closed);
    sheet(open, move || app.close_account_modal(), move || match app.account_modal.get() {
        AccountModal::Closed => None,
        AccountModal::SignIn => Some(sign_in_view(app)),
        AccountModal::VerifyCode => Some(verify_code_view(app)),
        AccountModal::Paywall => Some(paywall_view(app)),
        AccountModal::Account => Some(account_view(app)),
    })
}

fn sign_in_view(app: AppState) -> View {
    let email = app.auth_email;
    view()
        .gap(px(12.0))
        .child(bold("Sign in with email", 22.0, palette::INK))
        .child(label(
            "Sign in to host matches, unlock the full game, or claim a gift sent to your email. Joining a friend's room never requires an account.",
            13.0,
            palette::MUTED,
        ))
        .child(label("Email address", 12.0, palette::MUTED))
        .child(field("you@example.com", email))
        .child(dynamic(move || {
            let ok = !email.get().trim().is_empty() && !app.busy.get();
            Some(pill("Send 6-digit code", palette::GO, 0xffffff, ok, move || app.start_sign_in()))
        }))
        .child(pill("Cancel", 0x8a8070, 0xffffff, true, move || app.close_account_modal()))
}

fn verify_code_view(app: AppState) -> View {
    let code = app.auth_code;
    let email_text = app.auth_email.get_untracked();
    view()
        .gap(px(12.0))
        .child(bold("Enter your code", 22.0, palette::INK))
        .child(label(format!("We emailed a 6-digit code to {email_text}."), 13.0, palette::MUTED))
        .child(label("6-digit code", 12.0, palette::MUTED))
        .child(field("123456", code))
        .child(dynamic(move || {
            let digits = code.get().chars().filter(|c| c.is_ascii_digit()).count();
            let ok = digits == 6 && !app.busy.get();
            Some(pill("Verify & sign in", palette::GO, 0xffffff, ok, move || app.verify_sign_in()))
        }))
        .child(dynamic(move || {
            let busy = app.busy.get();
            Some(
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .child(view().flex_1().child(pill("Resend code", palette::INK, 0xffffff, !busy, move || {
                        app.start_sign_in()
                    })))
                    .child(view().flex_1().child(pill(
                        "Change email",
                        0x8a8070,
                        0xffffff,
                        !busy,
                        move || app.account_modal.set(AccountModal::SignIn),
                    ))),
            )
        }))
}

fn paywall_view(app: AppState) -> View {
    view()
        .gap(px(12.0))
        .child(dynamic(move || {
            let busy = app.busy.get();
            let acct = app.account.get();
            let price = acct.as_ref().map(|a| a.price_display.clone()).unwrap_or_else(|| "$5".to_owned());
            let checkout_enabled = acct.as_ref().is_some_and(|a| a.checkout_enabled);
            let email = acct.as_ref().map(|a| a.email.clone()).unwrap_or_default();

            let mut card = view()
                .gap(px(12.0))
                .child(bold("Unlock King's Cove", 22.0, palette::INK))
                .child(label(
                    format!(
                        "One-time {price} purchase unlocks creating unlimited matches, bot games, and tournaments forever. Your friends can always join for free."
                    ),
                    13.0,
                    palette::INK,
                ))
                .child(label(format!("Signed in as {email}"), 12.0, palette::MUTED));

            if checkout_enabled {
                card = card.child(pill(
                    format!("Unlock hosting ({price})"),
                    palette::GO,
                    0xffffff,
                    !busy,
                    move || app.start_self_checkout(),
                ));
            } else {
                card = card.child(
                    view().p(px(12.0)).rounded(px(12.0)).bg(hex(palette::PAPER_DIM)).child(label(
                        "Online checkout is coming soon. If someone gifted you a copy, tap Refresh status below.",
                        12.0,
                        palette::MUTED,
                    )),
                );
            }

            Some(
                card.child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(view().flex_1().child(pill(
                            "Account & Gifts",
                            palette::WARM,
                            0xffffff,
                            !busy,
                            move || app.account_modal.set(AccountModal::Account),
                        )))
                        .child(view().flex_1().child(pill(
                            "Refresh status",
                            palette::INK,
                            0xffffff,
                            !busy,
                            move || app.refresh_account(false),
                        ))),
                ),
            )
        }))
        .child(pill("Close", 0x8a8070, 0xffffff, true, move || app.close_account_modal()))
}

fn account_view(app: AppState) -> View {
    let show_admin = computed(move || app.account.with(|a| a.as_ref().is_some_and(|a| a.is_admin)));

    view()
        .gap(px(12.0))
        .child(bold("Your account", 22.0, palette::INK))
        // Status & self-unlock card (updates when account refreshes, never touches text fields below).
        .child(dynamic(move || {
            let busy = app.busy.get();
            let Some(acct) = app.account.get() else {
                return Some(view().child(label("Loading account…", 13.0, palette::MUTED)));
            };
            let price = acct.price_display.clone();
            let mut section = view().gap(px(10.0)).child(
                view()
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(hex(palette::PAPER_DIM))
                    .gap(px(6.0))
                    .child(bold(acct.email, 14.0, palette::INK))
                    .child(label(
                        if acct.owns_game {
                            "Host unlocked — create unlimited matches, bot games, and tournaments."
                        } else {
                            "Free account — you can join any room for free, or unlock hosting below."
                        },
                        12.0,
                        if acct.owns_game { palette::GO } else { palette::MUTED },
                    )),
            );
            if !acct.owns_game {
                if acct.checkout_enabled {
                    section = section.child(pill(
                        format!("Unlock hosting ({price} one-time)"),
                        palette::GO,
                        0xffffff,
                        !busy,
                        move || app.start_self_checkout(),
                    ));
                } else {
                    section = section.child(label("Online checkout is coming soon.", 12.0, palette::MUTED));
                }
            }
            Some(section)
        }))
        // Gift form — stable inputs so typing never loses focus.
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
                Some(pill(format!("Gift copy ({price})"), palette::WARM, 0xffffff, email_ok && !busy, move || {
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
                    Some(pill("Grant free copy", palette::INK, 0xffffff, ok, move || app.admin_grant_copy()))
                }))
        }))
        .child(divider())
        .child(dynamic(move || {
            let busy = app.busy.get();
            Some(
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .child(view().flex_1().child(pill("Refresh", palette::INK, 0xffffff, !busy, move || {
                        app.refresh_account(false)
                    })))
                    .child(view().flex_1().child(pill(
                        "Sign out",
                        palette::DANGER,
                        0xffffff,
                        !busy,
                        move || app.sign_out(),
                    ))),
            )
        }))
        .child(pill("Close", 0x8a8070, 0xffffff, true, move || app.close_account_modal()))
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
                            .child(small_btn("Save", palette::GO, 0xffffff, !busy, move || {
                                app.update_gift_recipient(gid.clone(), app.editing_gift_email.get_untracked())
                            }))
                            .child(small_btn("Cancel", 0x8a8070, 0xffffff, true, move || {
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
                        .child(small_btn("Resend email", palette::INK, 0xffffff, !busy, move || {
                            app.resend_gift(gid_r.clone())
                        }))
                        .child(small_btn("Edit email", 0x8a8070, 0xffffff, !busy, move || {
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

fn small_btn(text: &str, bg: u32, fg: u32, enabled: bool, on_press: impl Fn() + 'static) -> View {
    let b = view()
        .px(px(11.0))
        .py(px(7.0))
        .rounded(px(9.0))
        .bg(hex(bg))
        .opacity(if enabled { 1.0 } else { 0.45 })
        .child(bold(text, 12.0, fg));
    if enabled { b.active(|s| s.opacity(0.75)).on_press(on_press) } else { b }
}
