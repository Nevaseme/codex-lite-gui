//! Profile menu account rows through the real `Root`: a ChatGPT account shows no account row
//! (26.1120), `Sign in with ChatGPT` opens the sign-in screen, and `Cancel` keeps the session.
mod common;

use anyhow::{Result, ensure};
use app::Route;
use common::Fx;
use ui::ProfileAccount;

fn avatar(fx: &Fx) -> (f32, f32) {
    (26., fx.size.1 - 26.)
}

/// The sign-in screen's `Cancel`, 16 px from the right edge and 44 px from the top.
const CANCEL: (f32, f32) = (1230., 60.);

#[test]
fn sign_in_opens_and_cancel_keeps_the_session() -> Result<()> {
    let mut fx = Fx::new()?;
    fx.wait("account read", |fx| fx.shell(|s| s.account.is_some()))?;
    let account = fx.shell(|s| s.account.clone());
    ensure!(
        matches!(&account, Some(ProfileAccount::Chatgpt(Some(_)))),
        "{account:?}"
    );
    fx.click(avatar(&fx))?;
    ensure!(fx.shell(|s| s.profile_menu));
    fx.capture_evidence("CGX_ACCOUNT_SHOTS", "profile-menu")?;
    ensure!(
        fx.cx
            .debug_bounds(fx.window, "profile-switch-account")?
            .is_none(),
        "a ChatGPT account shows an account row"
    );
    fx.action(Box::new(ui::SwitchAccount))?;
    ensure!(fx.read(|root, _| root.signed_out()), "no sign-in screen");
    fx.capture_evidence("CGX_ACCOUNT_SHOTS", "sign-in-cancelable")?;
    fx.click(CANCEL)?;
    ensure!(fx.read(|root, _| !root.signed_out()), "Cancel kept sign-in");
    ensure!(fx.route() == Route::Home, "route {:?}", fx.route());
    ensure!(fx.shell(|s| s.account == account));
    Ok(())
}
