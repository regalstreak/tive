//! Where one was, to go back and forward through it as in a browser.

const MOST: usize = 100;

#[derive(Clone, Debug)]
pub struct Trail<T> {
    places: Vec<T>,
    at: usize,
}

impl<T> Default for Trail<T> {
    fn default() -> Self {
        Self { places: Vec::new(), at: 0 }
    }
}

impl<T: PartialEq> Trail<T> {
    /// One is here now. What was ahead is forgotten, unless one is where the trail already is.
    pub fn note(&mut self, place: T) {
        if self.places.get(self.at) == Some(&place) {
            return;
        }
        self.places.truncate(self.at + 1);
        self.places.push(place);
        if self.places.len() > MOST {
            self.places.remove(0);
        }
        self.at = self.places.len() - 1;
    }

    /// The nearest place before or after this one that is still there.
    pub fn go(&mut self, forward: bool, is_there: impl Fn(&T) -> bool) -> Option<&T> {
        let here = self.places.get(self.at)?;
        let fits = |at: &usize| self.places[*at] != *here && is_there(&self.places[*at]);
        let found = match forward {
            true => (self.at + 1..self.places.len()).find(fits),
            false => (0..self.at).rev().find(fits),
        }?;
        self.at = found;
        self.places.get(found)
    }
}

#[cfg(test)]
mod tests {
    use super::Trail;

    #[test]
    fn one_goes_back_and_forward_and_a_new_way_forgets_the_old_one() {
        let mut trail = Trail::default();
        assert_eq!(trail.go(false, |_| true), None);
        for place in ["a", "b", "b", "c", "d"] {
            trail.note(place);
        }
        assert_eq!(trail.go(false, |_| true), Some(&"c"));
        // Being there is no new place.
        trail.note("c");
        // What is gone is left out.
        assert_eq!(trail.go(false, |place| *place != "b"), Some(&"a"));
        assert_eq!(trail.go(false, |_| true), None);
        assert_eq!(trail.go(true, |_| true), Some(&"b"));
        trail.note("e");
        assert_eq!(trail.go(true, |_| true), None);
        assert_eq!(trail.go(false, |_| true), Some(&"b"));
        (0..500).for_each(|_| ["x", "y"].into_iter().for_each(|place| trail.note(place)));
        assert_eq!(trail.places.len(), super::MOST);
    }
}
