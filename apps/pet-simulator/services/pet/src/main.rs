use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zbus::blocking::{Connection, Proxy};

const INTERVAL_SECONDS: u64 = 5 * 60;

fn post_notification(pet: bool) -> zbus::Result<()> {
    let connection = Connection::system()?;
    let proxy = Proxy::new(
        &connection,
        "org.mosaic.Notifications",
        "/org/mosaic/Notifications",
        "org.mosaic.Notifications1",
    )?;
    let (title, description, priority) = if pet {
        ("Pet me!", "Your pet wants some attention.", "normal")
    } else {
        ("Feed me!", "Your pet is hungry.", "critical")
    };
    proxy.call(
        "PostNotification",
        &("pet-simulator-application", title, description, priority),
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    loop {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        let next_tick = now.as_secs() / INTERVAL_SECONDS + 1;
        let deadline = Duration::from_secs(next_tick * INTERVAL_SECONDS);
        thread::sleep(deadline - now);

        let tick = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() / INTERVAL_SECONDS;
        if let Err(error) = post_notification(tick % 2 == 1) {
            eprintln!("pet-simulator: notification failed: {error}");
        }
    }
}
