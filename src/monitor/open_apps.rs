#[derive(Clone, Debug, PartialEq)]
pub struct OpenAppWindow {
    pub id: u64,
    pub app_name: String,
    pub title: String,
    /// Optional miniature RGBA thumbnail `(width, height, rgba_bytes)`.
    pub preview_rgba: Option<(u32, u32, Vec<u8>)>,
}

/// Merges newly sampled open windows into the user's persisted `order` list,
/// preserving rearranged positions, appending new windows, and pruning closed ones.
pub fn merge_ordered_windows(
    current: Vec<OpenAppWindow>,
    order: &mut Vec<u64>,
) -> Vec<OpenAppWindow> {
    let current_ids: Vec<u64> = current.iter().map(|w| w.id).collect();
    order.retain(|id| current_ids.contains(id));
    for w in &current {
        if !order.contains(&w.id) {
            order.push(w.id);
        }
    }

    let mut ordered = Vec::with_capacity(order.len());
    for &id in order.iter() {
        if let Some(w) = current.iter().find(|w| w.id == id) {
            ordered.push(w.clone());
        }
    }
    ordered
}

/// Moves an item in `order` from `from_idx` to `to_idx`.
pub fn reorder_window(order: &mut Vec<u64>, from_idx: usize, to_idx: usize) -> bool {
    if from_idx >= order.len() || to_idx >= order.len() || from_idx == to_idx {
        return false;
    }
    let id = order.remove(from_idx);
    order.insert(to_idx, id);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_and_reorder_preserves_user_arrangement() {
        let mut order = Vec::new();
        let w1 = OpenAppWindow {
            id: 1,
            app_name: "Chrome".into(),
            title: "Docs".into(),
            preview_rgba: None,
        };
        let w2 = OpenAppWindow {
            id: 2,
            app_name: "Spotify".into(),
            title: "Music".into(),
            preview_rgba: None,
        };
        let w3 = OpenAppWindow {
            id: 3,
            app_name: "Code".into(),
            title: "PCHelper".into(),
            preview_rgba: None,
        };

        let merged = merge_ordered_windows(vec![w1.clone(), w2.clone()], &mut order);
        assert_eq!(merged.len(), 2);
        assert_eq!(order, vec![1, 2]);

        assert!(reorder_window(&mut order, 0, 1));
        assert_eq!(order, vec![2, 1]);

        // New window w3 appends, closed window w1 is pruned
        let merged2 = merge_ordered_windows(vec![w2.clone(), w3.clone()], &mut order);
        assert_eq!(order, vec![2, 3]);
        assert_eq!(merged2[0].app_name, "Spotify");
        assert_eq!(merged2[1].app_name, "Code");
    }
}
