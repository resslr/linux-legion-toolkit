use super::*;

fn play(number: u8) -> Value {
    json!({ "type": "macro", "action": format!("play-{number}") })
}

#[test]
fn a_rule_waits_for_the_end_of_its_macro_and_goes_on_when_it_is_stopped() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = ready_with(&desktop, json!({ "1": tap(A), "2": tap(A) })).await;
            let steps = json!([play(1), play(2), { "type": "notification", "text": "x" }]);
            let ends = async {
                desktop.until_called("play 1").await;
                pause(700).await;
                assert!(desktop.shared.calls().is_empty());
                macros.stop_macro().await.unwrap();
                desktop.until_called("play 2").await;
                desktop.end_run("").await;
            };
            let run = desktop.world.run_steps(steps);
            let (run, ()) = futures_util::future::join(run, ends).await;
            assert_eq!(run["state"], "done", "{run}");
            assert_eq!(
                run["steps"][0]["result"],
                "The macro was stopped before its end."
            );
            assert_eq!(run["steps"][1]["result"], Value::Null);
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_step_whose_typing_fails_is_reported_as_failed() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = ready_with(&desktop, json!({ "1": tap(A) })).await;
            let end = async {
                desktop.until_called("play 1").await;
                desktop.end_run("The kernel refused a key.").await;
            };
            let run = desktop.world.run_steps(json!([play(1)]));
            let (run, ()) = futures_util::future::join(run, end).await;
            assert_eq!(run["steps"][0]["error"], "The kernel refused a key.");

            let emitter = desktop.emitter();
            FakeHelper::ended(&emitter, 0, false, "No.").await.unwrap();
            until(&macros, |status| status["message"] == "No.").await;
            until_state(&macros, "ready").await;
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_helper_that_hangs_holds_up_rules_only_briefly() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = ready_with(&desktop, json!({ "1": tap(A) })).await;
            desktop.shared.desk().hangs = true;
            let start = Instant::now();
            let run = desktop.world.run_steps(json!([play(1)])).await;
            assert!(start.elapsed() < Duration::from_secs(2));
            assert_eq!(run["state"], "failed", "{run}");
            desktop.shared.desk().hangs = false;
            until_state(&macros, "ready").await;
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_helper_that_keeps_stopping_is_left_alone_until_the_user_wants_it() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = ready_with(&desktop, json!({ "1": tap(A) })).await;
            let crash = || async {
                desktop.helper.release_name(KEYS_NAME).await.unwrap();
                until_state(&macros, "interrupted").await;
                desktop.helper.request_name(KEYS_NAME).await.unwrap();
            };
            let stop = async {
                desktop.until_called("play 1").await;
                crash().await;
            };
            let run = desktop.world.run_steps(json!([play(1)]));
            let (run, ()) = futures_util::future::join(run, stop).await;
            let problem = run["steps"][0]["error"].as_str().unwrap();
            assert!(problem.contains("macro keys stopped"), "{problem}");
            until_state(&macros, "ready").await;
            for _ in 0..2 {
                crash().await;
                until_state(&macros, "ready").await;
            }
            crash().await;
            pause(600).await;
            until_state(&macros, "interrupted").await;
            macros.allow().await.unwrap();
            until_state(&macros, "ready").await;
        };
        alongside(watch, test).await;
    });
}

#[test]
fn a_helper_that_is_not_installed_is_said() {
    zbus::block_on(async {
        let desktop = Desktop::without_helper().await;
        let watch = desktop.world.agent().await;
        let test = async {
            let macros = desktop.macros().await;
            macros
                .save_macros(&document(json!({ "1": tap(A) })))
                .await
                .unwrap();
            let status = until_state(&macros, "failed").await;
            let message = status["message"].as_str().unwrap();
            assert!(message.contains("Install the toolkit again"), "{message}");
        };
        alongside(watch, test).await;
    });
}

#[test]
fn nothing_plays_between_falling_asleep_and_waking_up() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let watch = desktop.world.agent().await;
        let test = async {
            ready_with(&desktop, json!({ "1": tap(A) })).await;
            let run = desktop.world.run_before_sleep(json!([play(1)])).await;
            assert_eq!(
                run["steps"][0]["error"],
                "Macros do not play while the laptop goes to sleep."
            );
        };
        alongside(watch, test).await;
    });
}

struct FakeSaver(bool);

macro_rules! screen_saver {
    ($name:ident, $interface:literal) => {
        struct $name(FakeSaver);

        #[interface(name = $interface)]
        impl $name {
            fn get_active(&self) -> bool {
                self.0.0
            }

            #[zbus(signal)]
            async fn active_changed(emitter: &SignalEmitter<'_>, active: bool) -> zbus::Result<()>;
        }
    };
}

screen_saver!(Freedesktop, "org.freedesktop.ScreenSaver");
screen_saver!(Cinnamon, "org.cinnamon.ScreenSaver");

#[test]
fn the_screen_saver_of_any_desktop_pauses_macros() {
    zbus::block_on(async {
        let desktop = Desktop::new().await;
        let locker = desktop.world.bus.connect().await;
        let server = locker.object_server();
        let paths = ["/org/freedesktop/ScreenSaver", "/org/cinnamon/ScreenSaver"];
        let names = ["org.freedesktop.ScreenSaver", "org.cinnamon.ScreenSaver"];
        let freedesktop = Freedesktop(FakeSaver(false));
        server.at(paths[0], freedesktop).await.unwrap();
        let cinnamon = Cinnamon(FakeSaver(true));
        server.at(paths[1], cinnamon).await.unwrap();
        locker.request_name(names[0]).await.unwrap();
        let emitters = paths.map(|path| SignalEmitter::new(&locker, path).unwrap());
        let watch = desktop.world.agent().await;
        let test = async {
            ready_with(&desktop, json!({ "1": tap(A) })).await;
            let freedesktop = |active| Freedesktop::active_changed(&emitters[0], active);
            freedesktop(true).await.unwrap();
            desktop.until_called("pause").await;
            freedesktop(false).await.unwrap();
            desktop.until_called("go on").await;

            locker.request_name(names[1]).await.unwrap();
            desktop.until_called("pause").await;
            freedesktop(false).await.unwrap();
            pause(50).await;
            assert!(desktop.shared.calls().is_empty());
            Cinnamon::active_changed(&emitters[1], false).await.unwrap();
            desktop.until_called("go on").await;
            Cinnamon::active_changed(&emitters[1], true).await.unwrap();
            desktop.until_called("pause").await;
            locker.release_name(names[1]).await.unwrap();
            desktop.until_called("go on").await;
        };
        alongside(watch, test).await;
    });
}
