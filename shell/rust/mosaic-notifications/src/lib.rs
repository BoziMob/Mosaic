use zbus::blocking::{Connection, Proxy};

pub enum Priority {
    Normal,
    Critical,
}

pub struct NotificationClient {
    application_id: String,
}

impl NotificationClient {
    pub fn new(application_id: impl Into<String>) -> Self {
        Self {
            application_id: application_id.into(),
        }
    }

    pub fn post(&self, title: &str, description: &str, priority: Priority) -> zbus::Result<()> {
        let connection = Connection::system()?;
        let proxy = Proxy::new(
            &connection,
            "org.mosaic.Notifications",
            "/org/mosaic/Notifications",
            "org.mosaic.Notifications1",
        )?;
        let priority = match priority {
            Priority::Normal => "normal",
            Priority::Critical => "critical",
        };
        proxy.call(
            "PostNotification",
            &(self.application_id.as_str(), title, description, priority),
        )
    }
}
