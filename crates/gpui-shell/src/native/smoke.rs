use super::Workbench;
use gpui::{
    point, px, App, Entity, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, Window,
};
use gpui::{EntityInputHandler, Focusable};

fn drag(w: &mut Window, cx: &mut App, x: f32, y: f32, dx: f32, dy: f32) {
    let position = point(px(x), px(y));
    let button = MouseButton::Left;
    w.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            click_count: 1,
            modifiers: Default::default(),
            first_mouse: false,
        }),
        cx,
    );
    let position = point(px(x + dx), px(y + dy));
    w.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(button),
            modifiers: Default::default(),
        }),
        cx,
    );
    w.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            click_count: 1,
            modifiers: Default::default(),
        }),
        cx,
    );
}

fn keys(w: &mut Window, cx: &mut App, keys: &[&'static str]) {
    for key in keys {
        assert!(
            w.dispatch_keystroke(Keystroke::parse(key).expect("valid key"), cx),
            "{key}"
        );
    }
}

pub fn run(w: &Window, view: Entity<Workbench>) {
    w.on_next_frame(move |w, cx| {
        let edge = super::layout::RAIL + view.read(cx).project.model.width;
        drag(w, cx, edge, 160., 56., 0.);
        assert_eq!(view.read(cx).project.model.width, 304.);
        keys(
            w,
            cx,
            &["ctrl-t", "ctrl-tab", "ctrl-r", "ctrl-d", "ctrl-k", "ctrl-l"],
        );
        w.on_next_frame(move |w, cx| {
            let this = view.read(cx);
            assert_eq!(this.project.model.panes.len(), 3);
            assert_eq!(this.project.model.panes[0].tabs.len(), 2);
            assert_eq!(this.project.model.panes[0].selected, 0);
            assert_eq!(this.project.palette, 3);
            assert_eq!(this.project.language, 2);
            let size = w.viewport_size();
            let frame = |this: &Workbench| {
                this.project.model.tree.frame(
                    size.width.into(),
                    size.height.into(),
                    Some(this.project.model.width),
                )
            };
            let before = frame(this);
            let bar = before.handles[2].bar;
            drag(w, cx, bar.x + 40., bar.y + 3., 0., 35.);
            assert_eq!(frame(view.read(cx)).handles[2].bar.y, bar.y + 35.);
            drag(w, cx, 22., 68., 0., 0.);
            assert!(!view.read(cx).project.model.sidebar);
            keys(w, cx, &["ctrl-w", "ctrl-b", "ctrl-j"]);
            w.on_next_frame(move |w, cx| {
                let this = view.read(cx);
                assert_eq!(this.project.model.panes.len(), 2);
                assert!(this.project.model.sidebar);
                assert_eq!(this.project.model.active, this.project.model.panes[1].id);
                keys(w,cx,&["ctrl-n"]);
                w.on_next_frame(move |w,cx|{
                    assert!(view.read(cx).chrome.launch.is_some());
                    view.update(cx,|this,_|{let l=this.chrome.launch.as_mut().expect("launcher");l.agent=crate::model::Agent::PowerShell;l.installed=Some(vec![l.agent]);});
                    keys(w,cx,&["enter"]);
                    view.update(cx,|this,cx|{
                        assert_eq!(this.project.model.sessions.len(),1);assert_eq!(this.project.model.sessions[0].agent,crate::model::Agent::PowerShell);
                        let root=this.project.root.clone();
                        let id=this.project.model.sessions[0].id;
                        if let Some(parent)=root.parent(){
                            this.switch(parent.to_owned(),cx);
                            assert!(this.project.model.sessions.is_empty());
                        }
                        this.switch(root,cx);
                        assert!(this.failure.is_none(),"{:?}",this.failure);
                        let m=&this.project.model;
                        assert_eq!(m.panes.len(),2);
                        assert_eq!(m.pane(m.active).tab().session,Some(id));
                        assert_eq!(m.width,304.);
                        assert_eq!(this.project.palette,3);
                    });

                    w.on_next_frame(move |w,cx|{
                        keys(w,cx,&["ctrl-shift-p"]);
                        assert!(view.read(cx).chrome.menu.is_some());
                        w.on_next_frame(move|w,cx|{
                        keys(w,cx,&["escape"]);
                        w.on_next_frame(move|w,cx|{
                        assert!(view.read(cx).chrome.menu.is_none());
                        assert!(view.read(cx).database.recent().is_ok_and(|paths|paths.contains(&view.read(cx).project.root)));
                        assert!(!view.read(cx).recent.contains(&view.read(cx).project.root));
                        let term=view.read(cx).active_terminal().expect("live terminal").clone();
                        assert!(term.focus_handle(cx).is_focused(w));
                        keys(w,cx,&["ctrl-shift-f"]);
                        w.on_next_frame(move |w,cx| {
                            assert!(matches!(view.read(cx).tools.page, Some(crate::style::Command::Search)));
                            assert!(!term.focus_handle(cx).is_focused(w));
                            keys(w,cx,&["escape"]);
                            w.on_next_frame(move |w,cx| {
                                assert!(term.focus_handle(cx).is_focused(w));
                        term.update(cx,|t,cx|{
                            t.replace_and_mark_text_in_range(None,"中文",None,w,cx);
                            assert_eq!(t.marked_text_range(w,cx),Some(0..2));
                            t.unmark_text(w,cx);
                            t.replace_text_in_range(None,"Write-Output ('GPUI-'+'中文-OK')",w,cx);
                        });
                        keys(w,cx,&["enter"]);
                        cx.spawn(async move|cx|{
                            for _ in 0..120{
                                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                                if term.update(cx,|t,_|t.contains_output("GPUI-中文-OK")){
                                    println!("GPUI_NATIVE_OK keyboard tabs split resize theme locale sidebar projects sessions sqlite search-focus IME PowerShell");
                                    let _=cx.update(|cx|cx.quit());return
                                }
                            }
                            eprintln!("PTY echo timeout");std::process::exit(1);
                        }).detach();
                        });
                        });
                            });
                        });
                    });
                });
            });
        });
    });
}
