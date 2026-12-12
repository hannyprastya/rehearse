//! The fake app as a program: started by the runner with REHEARSE_URL,
//! REHEARSE_TOKEN and REHEARSE_NAME in its environment, as a real app is.

use rehearse_fake_app::{Ended, Options, serve};
use rehearse_ports::fake::ContractApp;
use rehearse_protocol::launch;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let options = Options::from_args(std::env::args().skip(1));
    let (Ok(url), Ok(token), Ok(name)) =
        (std::env::var(launch::URL), std::env::var(launch::TOKEN), std::env::var(launch::NAME))
    else {
        // Started by hand, with no runner: an app would run as usual. This one has nothing else to do.
        println!("rehearse-fake-app: no runner to dial (REHEARSE_URL is not set)");
        return;
    };
    println!("rehearse-fake-app: dialling the runner as `{name}`");
    match serve(&url, &token, &name, ContractApp::new(), options).await {
        Ok(Ended::Closed) => {}
        Ok(Ended::Crashed) => {
            eprintln!("rehearse-fake-app: crashing, as asked");
            std::process::exit(3);
        }
        Err(e) => {
            eprintln!("rehearse-fake-app: {e}");
            std::process::exit(2);
        }
    }
}
