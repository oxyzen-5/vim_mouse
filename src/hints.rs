//! Hint mode's labels: every clickable element in the focused window gets a short
//! label, your usual targets the shortest.
//!
//! Labels are prefix-free, so typing one never waits for more keys: the elements you
//! pick most (by your usual targets) get one key each, in rank order; the rest get two
//! keys, in reading order (top to bottom, then left to right), so the same window
//! labels the same way each time.

use crate::platform::{Elem, Point, Rect};

/// At most this many one-key labels, so plenty of first keys are left for the rest.
pub const MAX_SINGLE: usize = 8;
/// Elements whose centres are this close (per axis) are one target: a button and
/// the icon inside it.
const SAME_PX: i32 = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub rect: Rect,
    pub elem: Option<Elem>,
    pub label: String,
    /// One of your usual targets (it got a short label for that).
    pub usual: bool,
}

impl Hint {
    pub fn centre(&self) -> Point {
        (self.rect.x + self.rect.w / 2, self.rect.y + self.rect.h / 2)
    }
}

/// Label `targets` with `keys`. `usual`: your usual targets (point, weight, element),
/// which rank the elements they are on.
pub fn assign(keys: &[char], targets: Vec<(Rect, Option<Elem>)>, usual: &[(Point, f64, Option<Elem>)]) -> Vec<Hint> {
    // one target per place: the smallest of those sharing a centre
    let mut targets = targets;
    targets.sort_by_key(|(r, _)| r.w as i64 * r.h as i64);
    let mut kept: Vec<(Rect, Option<Elem>)> = Vec::new();
    for (r, e) in targets {
        let c = (r.x + r.w / 2, r.y + r.h / 2);
        let dup = kept.iter().any(|(k, _)| ((k.x + k.w / 2) - c.0).abs() <= SAME_PX && ((k.y + k.h / 2) - c.1).abs() <= SAME_PX);
        if !dup {
            kept.push((r, e));
        }
    }
    // reading order, rows of about 8 px so a slightly lower button is not a new row
    kept.sort_by_key(|(r, _)| (r.y / 8, r.x));

    let score = |(r, e): &(Rect, Option<Elem>)| -> f64 {
        usual
            .iter()
            .filter(|(p, _, ue)| match (ue, e) {
                (Some(ue), Some(e)) => ue == e,
                _ => r.contains(*p),
            })
            .map(|(_, w, _)| *w)
            .sum()
    };
    let n = kept.len();
    let mut ranked: Vec<(usize, f64)> = kept.iter().enumerate().map(|(i, t)| (i, score(t))).filter(|(_, s)| *s > 0.0).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));

    let k = keys.len();
    if k == 0 || n == 0 {
        return Vec::new();
    }
    // few enough for one key each: all single, usual ones first
    let singles = if n <= k { n } else { ranked.len().min(MAX_SINGLE).min(k - 1) };
    let usual_set: Vec<usize> = ranked.iter().take(singles).map(|(i, _)| *i).collect();
    let mut order = usual_set.clone();
    order.extend((0..n).filter(|i| !usual_set.contains(i)));

    let mut out = Vec::with_capacity(n);
    for (slot, &i) in order.iter().enumerate() {
        let label = if slot < singles {
            keys[slot].to_string()
        } else {
            let j = slot - singles;
            let first = singles + j / k;
            if first >= k {
                break; // more targets than two keys can name
            }
            format!("{}{}", keys[first], keys[j % k])
        };
        let (rect, elem) = kept[i].clone();
        out.push(Hint { rect, elem, label, usual: usual_set.contains(&i) });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> Vec<char> {
        "abcdefghijklmnopqrstuvwxyz".chars().collect()
    }

    fn button(x: i32, y: i32) -> (Rect, Option<Elem>) {
        (Rect::new(x, y, 30, 20), None)
    }

    #[test]
    fn few_targets_get_one_key_each_in_reading_order() {
        let h = assign(&keys(), vec![button(300, 10), button(10, 200), button(10, 12)], &[]);
        let got: Vec<(Point, &str)> = h.iter().map(|h| ((h.rect.x, h.rect.y), h.label.as_str())).collect();
        assert_eq!(got, vec![((10, 12), "a"), ((300, 10), "b"), ((10, 200), "c")]);
    }

    #[test]
    fn usual_targets_get_the_one_key_labels_and_the_rest_two_prefix_free() {
        let mut t: Vec<_> = (0..40).map(|i| button(10 + (i % 10) * 50, 10 + (i / 10) * 40)).collect();
        let send = Elem { role: 43, name: "Send".into() };
        t[33].1 = Some(send.clone());
        let usual = [((15, 15), 3.0, None), ((5, 900), 1.0, Some(send))]; // Send moved: found by name
        let h = assign(&keys(), t, &usual);
        assert_eq!(h.len(), 40);
        assert_eq!((h[0].rect.x, h[0].label.as_str(), h[0].usual), (10, "a", true));
        assert_eq!((h[1].elem.as_ref().unwrap().name.as_str(), h[1].label.as_str()), ("Send", "b"));
        assert!(h[2..].iter().all(|h| h.label.len() == 2 && !h.usual));
        // no label is the start of another
        for a in &h {
            for b in &h {
                assert!(a.label == b.label && a.rect == b.rect || !b.label.starts_with(&a.label), "{} {}", a.label, b.label);
            }
        }
        assert_eq!(h[2].label, "ca");
    }

    #[test]
    fn a_button_and_its_icon_are_one_target() {
        let outer = (Rect::new(100, 100, 40, 30), None);
        let icon = (Rect::new(110, 105, 20, 20), None);
        let h = assign(&keys(), vec![outer, icon], &[]);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].rect, Rect::new(110, 105, 20, 20));
    }

    #[test]
    fn more_targets_than_labels_are_cut() {
        let t: Vec<_> = (0..800).map(|i| button((i % 40) * 40, (i / 40) * 30)).collect();
        assert_eq!(assign(&keys(), t, &[]).len(), 26 * 26);
    }
}
