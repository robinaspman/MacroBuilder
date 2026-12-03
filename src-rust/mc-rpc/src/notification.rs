//! Notification types for mc-rpc (adapted from atom/src/notification.js)
//!
//! Toast-style alerts for AI agent feedback and user notifications.

use serde::{Deserialize, Serialize};

/// Notification types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationType {
    Fatal,
    Error,
    Warning,
    Info,
    Success,
}

impl NotificationType {
    pub fn default_icon(&self) -> &'static str {
        match self {
            Self::Fatal => "bug",
            Self::Error => "flame",
            Self::Warning => "alert",
            Self::Info => "info",
            Self::Success => "check",
        }
    }
}

/// A notification to the user
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notification {
    pub notification_type: NotificationType,
    pub message: String,
    pub detail: Option<String>,
    pub dismissable: bool,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

impl Notification {
    pub fn new(notification_type: NotificationType, message: impl Into<String>) -> Self {
        Self {
            notification_type,
            message: message.into(),
            detail: None,
            dismissable: true,
            timestamp: chrono::Utc::now(),
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn dismissable(mut self, dismissable: bool) -> Self {
        self.dismissable = dismissable;
        self
    }

    pub fn fatal(message: impl Into<String>) -> Self {
        Self::new(NotificationType::Fatal, message)
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::new(NotificationType::Error, message)
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(NotificationType::Warning, message)
    }

    pub fn info(message: impl Into<String>) -> Self {
        Self::new(NotificationType::Info, message)
    }

    pub fn success(message: impl Into<String>) -> Self {
        Self::new(NotificationType::Success, message)
    }

    pub fn icon(&self) -> &'static str {
        self.notification_type.default_icon()
    }
}

/// Notification manager for displaying multiple notifications
#[derive(Debug, Clone)]
pub struct NotificationManager {
    notifications: Vec<Notification>,
    max_notifications: usize,
}

impl NotificationManager {
    pub fn new() -> Self {
        Self {
            notifications: Vec::new(),
            max_notifications: 10,
        }
    }

    pub fn with_max(mut self, max: usize) -> Self {
        self.max_notifications = max;
        self
    }

    pub fn add(&mut self, notification: Notification) {
        self.notifications.push(notification);
        let overflow = self.notifications.len().saturating_sub(self.max_notifications);
        if overflow > 0 {
            self.notifications.drain(0..overflow);
        }
    }

    pub fn dismiss(&mut self, index: usize) {
        if index < self.notifications.len() {
            self.notifications.remove(index);
        }
    }

    pub fn clear(&mut self) {
        self.notifications.clear();
    }

    pub fn notifications(&self) -> &[Notification] {
        &self.notifications
    }

    pub fn active_count(&self) -> usize {
        self.notifications.len()
    }
}

impl Default for NotificationManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_notification_creation() {
        let n = Notification::info("Hello");
        assert_eq!(n.notification_type, NotificationType::Info);
        assert_eq!(n.message, "Hello");
        assert!(n.dismissable);
    }

    #[test]
    fn test_notification_with_detail() {
        let n = Notification::error("Failed").with_detail("File not found");
        assert_eq!(n.detail, Some("File not found".into()));
    }

    #[test]
    fn test_notification_manager() {
        let mut mgr = NotificationManager::new().with_max(3);

        mgr.add(Notification::info("1"));
        mgr.add(Notification::info("2"));
        mgr.add(Notification::info("3"));
        mgr.add(Notification::info("4")); // Should remove first

        assert_eq!(mgr.active_count(), 3);
    }
}
