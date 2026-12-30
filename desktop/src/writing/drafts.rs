//! What a person left on New message pages when they closed them. The
//! window keeps it until the message is sent or the app stops.

use super::handle;

/// What was on a page, as it was typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    pub to: String,
    pub body: String,
    pub tell: bool,
}

/// The drafts, the one left last at the end. Each is under the number of
/// the page it was left on, so no page's draft replaces another's.
#[derive(Debug, Default)]
pub struct Drafts {
    left: Vec<(u32, Draft)>,
    pages: u32,
}

impl Drafts {
    /// The number of a page that opens now.
    pub fn page(&mut self) -> u32 {
        self.pages += 1;
        self.pages
    }

    /// Keeps `draft` as what `page` has now, or nothing.
    pub fn leave(&mut self, page: u32, draft: Option<Draft>) {
        self.left.retain(|(kept, _)| *kept != page);
        self.left.extend(draft.map(|draft| (page, draft)));
    }

    /// Takes the draft left last.
    pub fn last(&mut self) -> Option<Draft> {
        self.left.pop().map(|(_, draft)| draft)
    }

    /// Takes the draft to the name `typed` left last.
    pub fn to(&mut self, typed: &str) -> Option<Draft> {
        let to = handle(typed)?;
        let place = self
            .left
            .iter()
            .rposition(|(_, draft)| handle(&draft.to).as_ref() == Some(&to))?;
        Some(self.left.remove(place).1)
    }

    /// Forgets them all, as signing out does.
    pub fn clear(&mut self) {
        self.left.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(to: &str, body: &str) -> Draft {
        Draft {
            to: to.to_owned(),
            body: body.to_owned(),
            tell: false,
        }
    }

    /// The drafts of three pages, the last with no name on it.
    fn three() -> Drafts {
        let mut drafts = Drafts::default();
        for (to, body) in [("Scout", "One"), ("@review-bot", "Two"), ("", "Three")] {
            let page = drafts.page();
            drafts.leave(page, Some(draft(to, body)));
        }
        drafts
    }

    #[test]
    fn each_recipient_has_a_draft_of_its_own() {
        let mut drafts = three();
        assert_eq!(drafts.to("@scout"), Some(draft("Scout", "One")));
        assert_eq!(drafts.to("@scout"), None);
        assert_eq!(drafts.to("review-bot"), Some(draft("@review-bot", "Two")));
    }

    #[test]
    fn a_draft_with_no_name_is_no_ones() {
        let mut drafts = three();
        assert_eq!(drafts.to(""), None);
        assert_eq!(drafts.to("@dana"), None);
        assert_eq!(drafts.last(), Some(draft("", "Three")));
        assert_eq!(drafts.last(), Some(draft("@review-bot", "Two")));
    }

    #[test]
    fn a_page_left_again_has_only_what_it_has_now() {
        let mut drafts = Drafts::default();
        let page = drafts.page();
        drafts.leave(page, Some(draft("scout", "One")));
        drafts.leave(page, Some(draft("scout", "One more")));
        assert_eq!(drafts.last(), Some(draft("scout", "One more")));
        assert_eq!(drafts.last(), None);
        drafts.leave(page, Some(draft("scout", "One")));
        drafts.leave(page, None);
        assert_eq!(drafts.last(), None);
    }

    #[test]
    fn signing_out_forgets_them() {
        let mut drafts = three();
        drafts.clear();
        assert_eq!(drafts.last(), None);
    }
}
