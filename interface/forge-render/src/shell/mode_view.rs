//! The view's transient state is the mode's it was set in (research/ui-audit/state-hunt.md): the
//! design's section view is the design's, as Inventor and SolidWorks keep it. An environment
//! opens on a view of its own (no cut it did not ask for); its Finish gives the design back as
//! it was. Each environment keeps what was set in it for the next time it is entered.
//!
//! The state is held in one place while its mode is shown (the view's `nav.section`, the
//! Inspect tab's `cut`), and here only while another mode is: nothing is copied both ways, so
//! the drawn view and the buttons read one value.

use super::env::EnvId;
use super::inspect::Section;
use std::collections::HashMap;

/// What a mode set on the view and takes with it when another is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModeView {
    /// The View tab's axis cut (`Nav::section`): the axis and where along it.
    pub axis: Option<(usize, f32)>,
    /// The Inspect tab's section view, and whether its dialog was up.
    pub cut: Option<Section>,
    pub section_open: bool,
}

/// A document's modes' views: the one shown (`mode`), and those put away.
#[derive(Clone, Debug, Default)]
pub struct ModeViews {
    /// The mode whose state is in the view now (None: the design).
    pub mode: Option<EnvId>,
    kept: HashMap<Option<EnvId>, ModeView>,
}

impl ModeViews {
    /// The view went from `self.mode` to `now`: `shown` (taken out of the view) is put away for
    /// the mode left, and what `now` had is given back to be put in. None: no change of mode.
    pub fn switch(&mut self, now: Option<EnvId>, shown: impl FnOnce() -> ModeView) -> Option<ModeView> {
        if self.mode == now {
            return None;
        }
        let was = std::mem::replace(&mut self.mode, now);
        let left = shown();
        if left != ModeView::default() {
            self.kept.insert(was, left);
        } else {
            self.kept.remove(&was);
        }
        Some(self.kept.remove(&now).unwrap_or_default())
    }

    /// What a mode not shown keeps (tests, the state hunt's harness).
    pub fn kept(&self, mode: Option<EnvId>) -> Option<&ModeView> {
        self.kept.get(&mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(a: usize) -> ModeView {
        ModeView {
            axis: Some((a, 1.0)),
            ..Default::default()
        }
    }

    #[test]
    fn each_mode_gets_its_own_back() {
        let mut m = ModeViews::default();
        assert_eq!(m.switch(None, || unreachable!()), None);
        // the design's cut is put away; the environment has none
        assert_eq!(
            m.switch(Some(EnvId::Thermoform), || axis(0)),
            Some(ModeView::default())
        );
        // one set in Thermoform, then straight into Render Studio
        assert_eq!(
            m.switch(Some(EnvId::RenderStudio), || axis(2)),
            Some(ModeView::default())
        );
        // Finish: the design's, as it was
        assert_eq!(m.switch(None, ModeView::default), Some(axis(0)));
        assert_eq!(m.kept(Some(EnvId::Thermoform)), Some(&axis(2)));
        assert_eq!(
            m.switch(Some(EnvId::Thermoform), ModeView::default),
            Some(axis(2))
        );
        // a design with none keeps none
        assert_eq!(m.kept(None), None);
    }
}
