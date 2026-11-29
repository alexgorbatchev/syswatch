//! Choosing one row or several.

/// A view's chosen rows: one that keys move from, others along with it, and
/// where a stretch of them began.
pub(crate) struct Choice<'a, K> {
    pub selected: &'a mut Option<K>,
    pub also: &'a mut Vec<K>,
    pub anchor: &'a mut Option<K>,
}

impl<K: Clone + PartialEq> Choice<'_, K> {
    /// Choose one row.
    pub fn one(self, key: K) {
        self.also.clear();
        *self.anchor = Some(key.clone());
        *self.selected = Some(key);
    }

    /// Choose every row from where the choice began to `row`.
    pub fn extend(self, keys: &[K], row: usize) {
        let Some(key) = keys.get(row) else {
            return;
        };
        let find = |key: &Option<K>| {
            let key = key.as_ref()?;
            keys.iter().position(|row| row == key)
        };
        let anchor = find(self.anchor).or_else(|| find(self.selected));
        let anchor = anchor.unwrap_or(row);
        *self.anchor = Some(keys[anchor].clone());
        *self.also = (anchor.min(row)..=anchor.max(row))
            .filter(|at| *at != row)
            .map(|at| keys[at].clone())
            .collect();
        *self.selected = Some(key.clone());
    }

    /// Add a row to the chosen ones, or leave it out. One always is.
    pub fn flip(self, key: K) {
        *self.anchor = Some(key.clone());
        if let Some(at) = self.also.iter().position(|chosen| *chosen == key) {
            self.also.remove(at);
        } else if self.selected.as_ref() != Some(&key) {
            self.also.extend(self.selected.replace(key));
        } else if let Some(other) = self.also.pop() {
            *self.selected = Some(other);
        }
    }
}
