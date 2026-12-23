//! Draws every page at desktop and phone width. Set `USBRIDGE_SCREENSHOTS`
//! to a folder to keep the pictures.

#[path = "../../../../client-rs/crates/app/tests/common/mod.rs"]
mod common;
mod sample;

use std::{fs::File, io::BufWriter, path::Path, sync::Arc};

use slint::{ComponentHandle, platform::software_renderer::PremultipliedRgbaColor};
use usbridge_agent::{app::App, ui::*, words};
use usbridge_agent_admin::{Admin, fake::Fake};
use usbridge_agent_host::autostart::Pretend;

fn save(folder: &Path, name: &str, pixels: &[PremultipliedRgbaColor], (width, height): (u32, u32)) {
    let file = BufWriter::new(File::create(folder.join(format!("{name}.png"))).unwrap());
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.red, p.green, p.blue]).collect();
    encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
}

#[test]
fn every_page_draws_at_both_widths() {
    let surface = common::install();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _inside = runtime.enter();
    let engine = Fake::start("screens");
    sample::fill(&engine);
    sample::waiting(&engine);
    let window = AgentWindow::new().unwrap();
    let app = App::new(Admin::new(engine.path().to_owned()), Arc::new(Pretend::default()), runtime.handle().clone(), &window);
    window.show().unwrap();
    let folder = std::env::var_os("USBRIDGE_SCREENSHOTS");
    let shell = window.global::<Shell>();
    for (size, suffix) in [((1080, 720), ""), ((390, 800), "-phone")] {
        let shot = |name: &str| {
            let pixels = common::draw(&surface, size.0, size.1);
            let first = pixels[0];
            let drawn = pixels.iter().filter(|p| (p.red, p.green, p.blue) != (first.red, first.green, first.blue)).count();
            assert!(drawn > 500, "{name}{suffix} is blank");
            if let Some(folder) = &folder {
                save(Path::new(folder), &format!("agent-{name}{suffix}"), &pixels, size);
            }
        };
        engine.set("/token/access/active", serde_json::Value::Null);
        shell.set_connected(false);
        shell.set_trouble("The agent is not running. This window opens by itself once it runs.".into());
        shot("disconnected");
        runtime.block_on(app.refresh(true));
        common::pump();
        assert!(shell.get_connected() && !shell.get_locked());
        for (page, name) in sample::PAGES {
            shell.set_page(page);
            shot(name);
        }
        for (language, (code, _)) in words::LANGUAGES.iter().enumerate().skip(1) {
            window.global::<Preferences>().invoke_set_language(language as i32);
            for (page, name) in sample::PAGES {
                shell.set_page(page);
                shot(&format!("{name}-{code}"));
            }
        }
        window.global::<Preferences>().invoke_set_language(0);
        window.global::<Overview>().set_code_shown(true);
        shell.set_page(Page::Overview);
        shot("overview-code");
        window.global::<Preferences>().invoke_open_news();
        for _ in 0..200 {
            common::pump();
            if shell.get_dialog() == Dialog::News {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for (dialog, name) in sample::DIALOGS {
            shell.set_dialog(dialog);
            shot(name);
        }
        shell.set_dialog(Dialog::None);
        window.global::<Access>().invoke_add();
        shot("dialog-share");
        window.global::<Apps>().invoke_edit("1".into());
        shot("dialog-app");
        window.global::<System>().invoke_act("usb".into());
        shot("dialog-confirm");
        sample::guest(&engine);
        runtime.block_on(app.refresh(true));
        common::pump();
        shot("locked");
        assert!(shell.get_locked() && shell.get_dialog() == Dialog::None);
    }
}
