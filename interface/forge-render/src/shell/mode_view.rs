//! The view's transient state is the mode's it was set in (research/ui-audit/state-hunt.md): the
//! design's section view is the design's, as Inventor and SolidWorks keep it. An environment
//! opens on a view of its own (no cut it did not ask for); its Finish gives the design back as
//! it was. Each environment keeps what was set in it for the next time it is entered.
//!
//! The state is held in one place while its mode is shown (the view's `nav.section`, the
//! Inspect tab's `cut`), and here only while another mode is: nothing is copied both ways, so
//! the drawn view and the buttons read one value.

use super::env::EnvId;
use super::inspect::{MeasurePanel, Section};
use std::collections::HashMap;

/// What a mode set on the view and takes with it when another is shown.
#[derive(Clone, Debug, Default)]
pub struct ModeView {
    /// The View tab's axis cut (`Nav::section`): the axis and where along it.
    pub axis: Option<(usize, f32)>,
    /// The Inspect tab's section view, and whether its dialog was up.
    pub cut: Option<Section>,
    pub section_open: bool,
    /// The E key's explode (`Nav::explode_to`): a mode entered exploded would show its subject
    /// pulled apart with no button saying so.
    pub explode: f32,
    /// Measure, with what it had picked: its picks are the mode's geometry, and in another mode
    /// its clicks would land on what that mode shows.
    pub measure: Option<MeasurePanel>,
    /// Where the view looked from. Given back only to the design: an environment frames its
    /// subject as it opens (docs/ux/STANDARD.md §2), so Finish puts the design's camera back.
    pub camera: Option<crate::camera::Camera>,
}

impl ModeView {
    /// Nothing set: what a mode never entered has.
    pub fn is_empty(&self) -> bool {
        self.axis.is_none()
            && self.cut.is_none()
            && !self.section_open
            && self.explode == 0.0
            && self.measure.is_none()
            && self.camera.is_none()
    }
}

/// A document's modes' views: the one shown (`mode`), and those put away.
#[derive(Clone, Debug, Default)]
pub struct ModeViews {
    /// The mode whose state is in the view now (None: the design).
    pub mode: Option<EnvId>,
    kept: HashMap<Option<EnvId>, ModeView>,
    /// The view's camera as it was last seen in the mode shown: what is put away on a switch
    /// (an environment may move the camera in the very frame it is entered).
    pub last_camera: Option<crate::camera::Camera>,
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
        if !left.is_empty() {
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

    fn ax(m: Option<ModeView>) -> Option<Option<(usize, f32)>> {
        m.map(|v| v.axis)
    }

    #[test]
    fn each_mode_gets_its_own_back() {
        let mut m = ModeViews::default();
        assert!(m.switch(None, || unreachable!()).is_none());
        // the design's cut is put away; the environment has none
        assert_eq!(ax(m.switch(Some(EnvId::Thermoform), || axis(0))), Some(None));
        // one set in Thermoform, then straight into Render Studio
        assert_eq!(ax(m.switch(Some(EnvId::RenderStudio), || axis(2))), Some(None));
        // Finish: the design's, as it was
        assert_eq!(ax(m.switch(None, ModeView::default)), Some(axis(0).axis));
        assert_eq!(
            m.kept(Some(EnvId::Thermoform)).map(|v| v.axis),
            Some(axis(2).axis)
        );
        assert_eq!(
            ax(m.switch(Some(EnvId::Thermoform), ModeView::default)),
            Some(axis(2).axis)
        );
        // a design with none keeps none
        assert!(m.kept(None).is_none());
    }
}
