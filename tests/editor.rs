use live_formant::{editor::*, engine::LFDisplay};
use std::time::{Duration, Instant};

#[test]
fn gestures() {
    let mut e = Editor::default();
    for (i, [x, y, w, h]) in BOXES[..9].iter().copied().enumerate() {
        assert_eq!(hit(x + w / 2., y + h / 2.), i as i32);
        assert!(w >= 44. && h >= 44.);
    }
    assert_eq!(hit(728., 330.), -1);
    assert!(e.action(1, 1, 456., 120., false).is_empty());
    assert!(matches!(
        &e.action(2, 1, 524., 120., false)[..],
        [Action::Begin(0), Action::Value(0, 1.)]
    ));
    e.action(2, 1, 592., 120., true);
    assert_eq!(e.values[0], 1.1);
    e.update(Some([2., 0., 0., 0., 0.]), None, Instant::now());
    e.action(2, 1, 558., 120., false);
    assert_eq!(e.values[0], 1.5);
    assert!(matches!(
        &e.action(5, 1, 0., 0., false)[..],
        [Action::Value(0, 0.), Action::End(0)]
    ));
    assert!(e.action(4, 1, 0., 0., false).is_empty());
    e.action(1, 7, 313., 355., false);
    e.action(2, 7, 313., 373., false);
    assert_eq!(e.values[3], -3.);
    e.action(4, 7, 0., 0., false);
    assert_eq!(e.action(3, 8, 0., 0., false).len(), 3);
    assert_eq!(e.values, [0.; 5]);
    assert_eq!(e.action(6, 3, 0., 0., true).len(), 2);
    assert_eq!(e.action(6, 3, 0., 0., true).len(), 1);
    assert_eq!(e.action(4, 3, 0., 0., true).len(), 1);
    assert_eq!(e.values[1], 0.02);
}
#[test]
fn status_and_focus() {
    let t = Instant::now();
    let mut e = Editor::default();
    for ja in [false, true] {
        e.ja = ja;
        e.stream(3);
        let status = |e: &Editor, ms| e.info(t + Duration::from_millis(ms)).status;
        assert_eq!(status(&e, 0), e.tr("No display data", "表示データなし"));
        e.action(0, 0, 0., 0., false);
        for (v, col) in [(0., 0x004f50), (1., 0xffffff)] {
            e.values[4] = v;
            let mut scene = Scene::default();
            scene.draw(&e, &e.info(t));
            assert_eq!(scene.0.last().unwrap().color, col);
        }
        let mut d = LFDisplay {
            frames: 64,
            rate: 48000,
            flags: 32,
            ..Default::default()
        };
        e.update(None, Some(d), t);
        assert_eq!(
            status(&e, 499),
            e.tr("Bypassed · Original level", "バイパス中 · 原音の音量")
        );
        assert_eq!(status(&e, 500), e.tr("No display data", "表示データなし"));
        e.stream(1);
        assert_eq!(status(&e, 501), e.tr("Standby", "待機中"));
        e.stream(2);
        assert_eq!(
            status(&e, 501),
            e.tr("Unsupported sample rate", "未対応のサンプルレート")
        );
        d.flags = 8 | 64;
        e.update(None, Some(d), t);
        assert_eq!(
            status(&e, 1999),
            e.tr("Input error · Check source", "入力異常 · 音源を確認")
        );
        assert_eq!(status(&e, 2000), e.tr("No display data", "表示データなし"));
        d.flags = 16 | 32;
        e.update(None, Some(d), t);
        e.stream(1);
        assert_eq!(
            status(&e, 3000),
            e.tr(
                "Muted · Restart processing in host",
                "消音中 · ホストで処理を再開"
            )
        );
    }
}
