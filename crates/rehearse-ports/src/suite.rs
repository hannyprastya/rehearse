//! The suite every [`Driver`] must pass, written against the contract
//! alone. It needs the driver's app to be the contract app
//! ([`crate::fake::ContractApp`]), freshly started on its sign-in screen;
//! the Flutter example app has the same screen.

use std::time::Duration;

use rehearse_protocol::{Ability, Action, ErrorCode, NodeId};

use crate::Driver;
use crate::fake::CONTRACT_PIN;

/// Runs the suite. Returns every check that failed, by name.
pub async fn driver_contract(d: &dyn Driver) -> Result<(), Vec<String>> {
    let mut failed = Vec::new();
    macro_rules! check {
        ($name:expr, $ok:expr) => {
            if !$ok {
                failed.push(String::from($name));
            }
        };
    }

    let hello = d.hello();
    check!("hello names a protocol it speaks", hello.protocols.iter().any(|p| p == rehearse_protocol::PROTOCOL));
    check!("it can give a tree and act", d.can(Ability::Tree) && d.can(Ability::Act));
    check!("its screen has a size", hello.screen.width > 0.0 && hello.screen.height > 0.0);
    check!("ping answers", d.ping().await.is_ok());

    let settled = tokio::time::timeout(Duration::from_secs(5), d.settle(Duration::from_secs(2))).await;
    check!("settle returns within its budget", matches!(settled, Ok(Ok(_))));

    let tree = match d.tree().await {
        Ok(t) => t,
        Err(e) => {
            failed.push(format!("tree: {e}"));
            return Err(failed);
        }
    };
    let by_id =
        |t: &rehearse_protocol::Tree, id: &str| t.elements.iter().find(|e| e.id.as_deref() == Some(id)).cloned();
    let pin = by_id(&tree, "pin");
    let sign_in = by_id(&tree, "signIn");
    check!("the tree has the PIN field and the sign-in button", pin.is_some() && sign_in.is_some());
    check!(
        "children follow their parents",
        tree.elements
            .iter()
            .enumerate()
            .all(|(i, e)| e.parent.is_none_or(|p| tree.elements[..i].iter().any(|q| q.node == p)))
    );
    let (Some(pin), Some(sign_in)) = (pin, sign_in) else { return Err(failed) };

    check!("setText is done", d.act(Action::SetText { node: pin.node, text: CONTRACT_PIN.into() }).await.is_ok());
    let tree = d.tree().await.unwrap_or_default();
    check!("the field shows the text set", by_id(&tree, "pin").and_then(|e| e.value).as_deref() == Some(CONTRACT_PIN));

    let stale = d.act(Action::Tap { node: Some(NodeId(9_999_999)), point: None }).await;
    check!(
        "an action on a node that isn't there fails as stale_ref",
        matches!(stale, Err(ref e) if e.code == ErrorCode::StaleRef)
    );

    check!("tap is done", d.act(Action::Tap { node: Some(sign_in.node), point: None }).await.is_ok());
    let _ = d.settle(Duration::from_secs(2)).await;
    let tree = d.tree().await.unwrap_or_default();
    check!(
        "tapping sign in leads home",
        tree.elements.iter().any(|e| e.label.as_deref().is_some_and(|l| l.lines().any(|x| x.trim() == "Signed in")))
    );

    if d.can(Ability::Screenshot) {
        let png = d.screenshot().await;
        check!("a screenshot is a PNG", matches!(png, Ok(ref b) if b.starts_with(b"\x89PNG\r\n\x1a\n")));
    }
    if d.can(Ability::Network) {
        check!(
            "network can go offline and back",
            d.set_network(false).await.is_ok() && d.set_network(true).await.is_ok()
        );
    }

    if failed.is_empty() { Ok(()) } else { Err(failed) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::fake::{ContractApp, FakeDriver};

    #[tokio::test]
    async fn the_fake_driver_passes() {
        let d = FakeDriver::new(ContractApp::new());
        driver_contract(d.as_ref()).await.unwrap();
    }

    #[tokio::test]
    async fn a_driver_that_ignores_actions_fails() {
        #[derive(Debug)]
        struct Deaf(ContractApp);
        impl crate::fake::FakeApp for Deaf {
            fn tree(&self) -> Vec<rehearse_protocol::Element> {
                crate::fake::FakeApp::tree(&self.0)
            }
            fn act(&mut self, _: &Action) -> Result<(), crate::DriverError> {
                Ok(())
            }
        }
        let d = FakeDriver::new(Deaf(ContractApp::new()));
        let failed = driver_contract(d.as_ref()).await.unwrap_err();
        assert!(failed.iter().any(|f| f.contains("shows the text set")), "{failed:?}");
        assert!(failed.iter().any(|f| f.contains("stale_ref")), "{failed:?}");
    }
}
