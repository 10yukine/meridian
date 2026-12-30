//! Android Add sheet keyboard geometry; the painted route keeps its original viewport.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AddImeViewport {
    pub(super) ticket: Option<u64>,
    pub(super) shell: [u32; 2],
    pub(super) obscured: u32,
}

impl AddImeViewport {
    pub(super) fn update(&mut self, ticket: Option<u64>, surface: [u32; 2], overlap: u32) -> bool {
        let before = *self;
        *self = if ticket.is_none() || surface.contains(&0) {
            Self::default()
        } else {
            // One live Add session at one width. A window resize removes pixels before
            // Android reports overlap; keep just that shell's stable geometry. A rotation
            // or reopened sheet starts from the newly observed surface, not an old height.
            let height = if before.ticket == ticket && before.shell[0] == surface[0] {
                before.shell[1].max(surface[1])
            } else {
                surface[1]
            };
            Self {
                ticket,
                shell: [surface[0], height],
                obscured: height - surface[1] + overlap.min(surface[1]),
            }
        };
        before != *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboards_use_the_live_edge_without_relayout_or_double_subtracting() {
        let mut v = AddImeViewport::default();
        let full = [1080, 2320];
        let key = Some(9);
        assert!(v.update(key, full, 0));
        for obscured in [1, 162, 485, 991, 1210, 1850] {
            // Overlay, partial platform resize, and already-resized: same visible edge.
            v.update(key, full, obscured);
            assert_eq!(v.shell, full);
            assert_eq!(v.obscured, obscured);
            v.update(key, [1080, 2320 - obscured / 2], obscured - obscured / 2);
            assert_eq!(v.shell, full);
            assert_eq!(v.obscured, obscured);
            v.update(key, [1080, 2320 - obscured], 0);
            assert_eq!(v.shell, full);
            assert_eq!(v.obscured, obscured);
        }
        assert!(v.update(key, full, 0));
        assert_eq!(v.shell, full);
        assert_eq!(v.obscured, 0);
        assert!(!v.update(key, full, 0));
    }

    #[test]
    fn rotation_new_sheet_and_no_surface_cannot_reuse_old_geometry() {
        let mut v = AddImeViewport::default();
        v.update(Some(1), [1080, 2320], 0);
        v.update(Some(1), [2320, 960], 0);
        assert_eq!(v.shell, [2320, 960]);
        assert_eq!(v.obscured, 0);
        v.update(Some(2), [2320, 700], 10_000);
        assert_eq!(v.shell, [2320, 700]);
        assert_eq!(v.obscured, 700);
        v.update(Some(2), [0, 0], 0);
        assert_eq!(v, AddImeViewport::default());
        v.update(None, [1080, 2320], 991);
        assert_eq!(v, AddImeViewport::default());
    }
}
