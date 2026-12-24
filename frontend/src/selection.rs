//! Picking several items of a list at once, for deleting them together.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    chosen: Vec<String>,
    anchor: Option<String>,
}

impl Selection {
    pub fn contains(&self, id: &str) -> bool {
        self.chosen.iter().any(|c| c == id)
    }

    /// Toggle one item. With `range` (Shift), choose everything between the
    /// last item clicked and this one instead.
    pub fn click(&mut self, order: &[String], id: &str, range: bool) {
        let place = |wanted: &str| order.iter().position(|o| o == wanted);
        let from = self.anchor.as_deref().filter(|_| range).and_then(place);
        if let (Some(from), Some(to)) = (from, place(id)) {
            for item in &order[from.min(to)..=from.max(to)] {
                if !self.contains(item) {
                    self.chosen.push(item.clone());
                }
            }
        } else if self.contains(id) {
            self.chosen.retain(|c| c != id);
        } else {
            self.chosen.push(id.to_string());
        }
        self.anchor = Some(id.to_string());
    }

    pub fn choose_all(&mut self, ids: Vec<String>) {
        self.chosen = ids;
        self.anchor = None;
    }

    /// The chosen items that still exist, in list order. Another device may
    /// have deleted some of them since they were chosen.
    pub fn among(&self, order: &[String]) -> Vec<String> {
        order
            .iter()
            .filter(|id| self.contains(id))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn a_click_toggles_one_item() {
        let order = ids("a b c");
        let mut selection = Selection::default();
        selection.click(&order, "b", false);
        selection.click(&order, "a", false);
        assert_eq!(selection.among(&order), ids("a b"));
        selection.click(&order, "b", false);
        assert_eq!(selection.among(&order), ids("a"));
    }

    #[test]
    fn a_range_runs_either_way_and_never_unselects() {
        let order = ids("a b c d e");
        let mut selection = Selection::default();
        selection.click(&order, "d", false);
        selection.click(&order, "b", true);
        assert_eq!(selection.among(&order), ids("b c d"));
        selection.click(&order, "c", true);
        assert_eq!(selection.among(&order), ids("b c d"));
    }

    #[test]
    fn a_range_without_a_starting_point_is_a_click() {
        let order = ids("a b c");
        let mut selection = Selection::default();
        selection.click(&order, "c", true);
        assert_eq!(selection.among(&order), ids("c"));
    }

    #[test]
    fn items_that_are_gone_are_not_reported() {
        let mut selection = Selection::default();
        selection.choose_all(ids("a b c"));
        assert_eq!(selection.among(&ids("c a")), ids("c a"));
    }
}
