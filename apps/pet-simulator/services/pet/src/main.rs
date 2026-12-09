use mosaic_notifications::{NotificationClient, Priority};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const INTERVAL_SECONDS: u64 = 5 * 60;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let notifications = NotificationClient::new("pet-simulator-application");
    loop {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        let next_tick = now.as_secs() / INTERVAL_SECONDS + 1;
        let deadline = Duration::from_secs(next_tick * INTERVAL_SECONDS);
        thread::sleep(deadline - now);

        let tick = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() / INTERVAL_SECONDS;
        let (title, description, priority) = if tick % 2 == 1 {
            (
                "Pet me!",
                "Your pet wants some attention.",
                Priority::Normal,
            )
        } else {
            ("Feed me!", "Your pet is hungry.", Priority::Critical)
        };
        if let Err(error) = notifications.post(title, description, priority) {
            eprintln!("pet-simulator: notification failed: {error}");
        }
    }
}
