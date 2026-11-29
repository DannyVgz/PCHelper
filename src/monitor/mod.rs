pub mod app_usage;
pub mod device;
pub mod music;
pub mod network;
pub mod notifications;
pub mod open_apps;
pub mod performance;
pub mod storage;
pub mod system_info;

/// Identifiers for the 5 carousel pages.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageId {
    Storage = 0,
    Performance = 1,
    AppUsage = 2,
    Network = 3,
    Device = 4,
}

impl PageId {
    pub const COUNT: usize = 5;

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(index: usize) -> Self {
        match index % Self::COUNT {
            0 => Self::Storage,
            1 => Self::Performance,
            2 => Self::AppUsage,
            3 => Self::Network,
            _ => Self::Device,
        }
    }

    pub fn next(self) -> Self {
        Self::from_index((self.index() + 1) % Self::COUNT)
    }

    pub fn prev(self) -> Self {
        Self::from_index((self.index() + Self::COUNT - 1) % Self::COUNT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_navigation_wraps_around() {
        assert_eq!(PageId::Device.next(), PageId::Storage);
        assert_eq!(PageId::Storage.prev(), PageId::Device);
        assert_eq!(PageId::Storage.next(), PageId::Performance);
        assert_eq!(PageId::Performance.prev(), PageId::Storage);
        assert_eq!(PageId::from_index(7), PageId::AppUsage);
    }
}
