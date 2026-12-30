//! How each verb is carried out. Grouped as in `rehearse-flow`'s `steps/`.
//! The match below must name every verb: a verb added to the list with
//! no arm here does not compile.

pub(crate) mod ai;
mod app;
mod device;
mod gesture;
pub(crate) mod http;
mod input;
mod look;
mod other;
mod script;
mod system;

use rehearse_flow::{Step, StepKind};

use crate::pipeline::StepResult;
use crate::run::FlowRun;

pub(crate) async fn execute(run: &mut FlowRun<'_>, step: &Step, path: &[usize]) -> StepResult {
    match &step.kind {
        StepKind::Tap(a) => gesture::tap(run, step, a).await,
        StepKind::DoubleTap(a) => gesture::double_tap(run, step, a).await,
        StepKind::LongPress(a) => gesture::long_press(run, step, a).await,
        StepKind::Swipe(a) => gesture::swipe(run, step, a).await,
        StepKind::Scroll(a) => gesture::scroll(run, step, a).await,
        StepKind::SetText(a) => input::set_text(run, step, a).await,
        StepKind::ChooseFile(a) => input::choose_file(run, step, a).await,
        StepKind::Type(a) => input::type_text(run, step, a).await,
        StepKind::Erase(a) => input::erase(run, step, a).await,
        StepKind::Key(a) => input::key(run, step, a).await,
        StepKind::See(a) => look::see(run, step, a).await,
        StepKind::NotSee(a) => look::not_see(run, step, a).await,
        StepKind::Read(a) => look::read(run, step, a).await,
        StepKind::Screenshot(a) => look::screenshot(run, step, a, path).await,
        StepKind::MatchScreenshot(a) => look::match_screenshot(run, step, a, path).await,
        StepKind::Wait(a) => other::wait(run, a).await,
        StepKind::Network(a) => other::network(run, step, a).await,
        StepKind::Run(a) => other::run_command(run, step, a).await,
        StepKind::Repeat(a) => other::repeat(run, step, a, path).await,
        StepKind::Retry(a) => other::retry(run, step, a, path).await,
        StepKind::FlowStep(a) => other::flow(run, step, a, path).await,
        StepKind::Http(a) => http::http(run, a, path).await,
        StepKind::Script(a) => script::script(run, a, path).await,
        StepKind::Eval(a) => script::eval(run, a, path).await,
        StepKind::Check(a) => script::check(run, a, path).await,
        StepKind::Launch(a) => app::launch(run, step, a).await,
        StepKind::Stop(_) => app::stop(run, step).await,
        StepKind::Kill(_) => app::kill(run, step).await,
        StepKind::ClearState(_) => app::clear_state(run, step).await,
        StepKind::OpenLink(a) => app::open_link(run, step, a).await,
        StepKind::Back(_) => app::back(run, step).await,
        StepKind::Permissions(a) => app::permissions(run, step, path, a).await,
        StepKind::Location(a) => device::location(run, step, a).await,
        StepKind::Travel(a) => device::travel(run, step, a).await,
        StepKind::Orientation(a) => device::orientation(run, step, a).await,
        StepKind::DarkMode(a) => device::dark_mode(run, step, a).await,
        StepKind::Window(a) => device::window(run, step, a).await,
        StepKind::AddMedia(a) => device::add_media(run, step, a).await,
        StepKind::Clipboard(a) => device::clipboard(run, step, a).await,
        StepKind::HideKeyboard(_) => device::hide_keyboard(run, step).await,
        StepKind::Paste(_) => device::paste(run, step).await,
        StepKind::Ai(a) => ai::ai(run, step, a, path).await,
        StepKind::System(a) => system::system(run, step, a, path).await,
    }
}
