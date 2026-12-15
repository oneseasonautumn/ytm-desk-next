//! Standalone comparison. No account, player, profile or main window is loaded.
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
    time::Duration,
};
use tauri::{WebviewUrl, WebviewWindowBuilder};

fn sample() -> Value {
    let mut lines = Vec::new();
    for i in 0..6 {
        let t = i * 3;
        let (text, roma, trans) = if i % 2 == 0 {
            (
                ["星の", "光を", "たどって"],
                ["Hoshi no", "hikari o", "tadotte"],
                "循着星光前行",
            )
        } else {
            (
                ["風に", "歌を", "乗せよう"],
                ["Kaze ni", "uta o", "noseyou"],
                "让风捎去这首歌",
            )
        };
        let words = |arr: [&str; 3]| {
            arr.iter()
                .enumerate()
                .map(|(j, s)| json!({"text":s,"start":t+j,"end":t+j+1}))
                .collect::<Vec<_>>()
        };
        lines.push(json!({"time":t,"text":text.concat(),"words":words(text),"romanization":roma.join(" "),"romanizationWords":words(roma),"translation":trans}));
    }
    json!({"title":"Test","artist":"YTM Desk","position":0.0,"rate":1.0,"playing":true,"synced":true,"epoch":1,
      "rect":[32,80,900,220],"lines":lines,"config":{"fontSize":32,"opacity":70,"bgOpacity":0,"color":"#ffffff","layout":"horizontal","align":"center","showTranslation":true,"showRomanization":true}})
}

#[tauri::command]
fn overlay_ready(window: tauri::WebviewWindow) -> Value {
    if window.label() == "overlay" {
        sample()
    } else {
        Value::Null
    }
}
#[tauri::command]
fn web_frames(fps: f64) {
    println!("web_rAF={fps:.1}");
}

fn main() {
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    let mode = std::env::args().nth(1).unwrap();
    let profile = tempfile::tempdir().unwrap();
    let data = profile.path().to_owned();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![overlay_ready,web_frames])
        .setup(move |app| {
            let url = WebviewUrl::App("overlay.html".into());
            WebviewWindowBuilder::new(app,"baseline",url.clone()).data_directory(data.clone())
              .visible(false).build()?;
            let h=app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                let mut child = None;
                match mode.as_str() {
                    "web" => {
                        let win=WebviewWindowBuilder::new(&h,"overlay",url)
                          .data_directory(data).transparent(true).decorations(false).shadow(false).always_on_top(true)
                          .skip_taskbar(true).focused(false).visible(false).inner_size(900.,220.).position(32.,80.)
                          .initialization_script(r#"let n=0,start=0;const raf=window.requestAnimationFrame.bind(window);
                            window.requestAnimationFrame = cb=>raf(t=>{if(!start)start=t; if(t-start>=1000){
                               window.__TAURI__.core.invoke('web_frames',{fps:n*1000/(t-start)}); n=0;start=t;
                            } n++;cb(t)})"#).build().unwrap();
                        win.set_ignore_cursor_events(true).unwrap();
                        win.set_focusable(false).unwrap();
                        win.show().unwrap();
                    }
                    "gpui" => {
                        let mut c=Command::new(std::env::args().nth(2).unwrap()).args(["--stdin","--frame-stats"]).stdin(Stdio::piped()).spawn().unwrap();
                        writeln!(c.stdin.as_mut().unwrap(),"{}",sample()).unwrap();
                        child=Some(c);
                    }
                    "base" => (),
                    _ => panic!("base, web or gpui"),
                }
                println!("running {mode}");
                std::thread::sleep(Duration::from_secs(12));
                if let Some(mut c)=child {drop(c.stdin.take()); let _=c.wait();}
                h.exit(0);
            });
            Ok(())
        }).build(ctx).unwrap().run_return(|_,_|{});
}
