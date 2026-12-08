mod bridge;
use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QUrl, QString};

fn main() {
    unsafe { std::env::set_var("QT_QUICK_CONTROLS_STYLE", "Fusion") };
    let mut app = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from(&QString::from("qrc:/qt/qml/PixelCommander/qml/main.qml")));
    }
    if let Some(app) = app.as_mut() { app.exec(); }
}
