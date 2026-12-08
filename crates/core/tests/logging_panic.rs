//! The panic hook writes the panic location into the log file.

use gitoodo_core::logging;

#[test]
fn panic_is_logged_with_its_location() {
    let dir = tempfile::tempdir().unwrap();
    assert!(logging::init(dir.path(), Some(logging::LogLevel::Info)));
    let result = std::thread::spawn(|| {
        std::panic::panic_any("boom in worker".to_owned());
    })
    .join();
    assert!(result.is_err());
    logging::flush();
    let text = std::fs::read_to_string(dir.path().join(logging::LOG_FILE_NAME)).unwrap();
    let line = text
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|v| v["event"] == "panic")
        .unwrap();
    assert_eq!(line["level"], "error");
    let location = line["ctx"]["location"].as_str().unwrap();
    assert!(location.contains("logging_panic.rs:"), "{location}");
    assert_eq!(line["ctx"]["payload"], "boom in worker");
}
