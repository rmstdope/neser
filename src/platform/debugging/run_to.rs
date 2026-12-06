//! The one shape a console debugger's Run to takes: armed with a target, judged by the core
//! while the game runs, cleared when the game stops. It lives here, not in the breakpoint
//! list, so it never shows there or in the `.debug` file.

/// What a console's Run to waits for, and how its core answers "has that happened since I was
/// armed?".
pub trait RunToTarget: Copy {
    /// The emulator core the judgement reads (and may drain events from).
    type Core;

    /// Whether the target has happened since arming; checked after each instruction.
    fn has_happened(&self, core: &mut Self::Core) -> bool;

    /// Whether it is about to happen at the next instruction; checked before each one.
    fn about_to_happen(&self, _core: &Self::Core) -> bool {
        false
    }
}

/// A one-shot stop: at most one target armed at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunTo<T: RunToTarget> {
    target: Option<T>,
}

impl<T: RunToTarget> Default for RunTo<T> {
    fn default() -> Self {
        Self { target: None }
    }
}

impl<T: RunToTarget> RunTo<T> {
    /// Arm a target, replacing any armed one.
    pub fn arm(&mut self, target: T) {
        self.target = Some(target);
    }

    /// Disarm.
    pub fn clear(&mut self) {
        self.target = None;
    }

    pub fn is_armed(&self) -> bool {
        self.target.is_some()
    }

    /// The armed target, if any.
    pub fn target(&self) -> Option<T> {
        self.target
    }

    /// Whether the armed target is about to happen (false when nothing is armed).
    pub fn is_about_to_happen(&self, core: &T::Core) -> bool {
        self.target.is_some_and(|t| t.about_to_happen(core))
    }

    /// Whether the armed target has happened since arming (false when nothing is armed).
    pub fn has_happened(&self, core: &mut T::Core) -> bool {
        self.target.is_some_and(|t| t.has_happened(core))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    struct AtCount(u32);

    impl RunToTarget for AtCount {
        type Core = u32;
        fn has_happened(&self, core: &mut u32) -> bool {
            *core >= self.0
        }
        fn about_to_happen(&self, core: &u32) -> bool {
            *core + 1 == self.0
        }
    }

    #[test]
    fn unarmed_judges_nothing() {
        let mut run_to = RunTo::<AtCount>::default();
        let mut core = 99;
        assert!(!run_to.is_armed());
        assert!(!run_to.has_happened(&mut core));
        assert!(!run_to.is_about_to_happen(&core));
        run_to.clear();
        assert_eq!(run_to.target(), None);
    }

    #[test]
    fn armed_is_judged_by_the_core_until_cleared() {
        let mut run_to = RunTo::default();
        run_to.arm(AtCount(5));
        let mut core = 4;
        assert!(run_to.is_armed());
        assert!(run_to.is_about_to_happen(&core));
        assert!(!run_to.has_happened(&mut core));
        core = 5;
        assert!(run_to.has_happened(&mut core));
        run_to.clear();
        assert!(!run_to.is_armed());
        assert!(!run_to.has_happened(&mut core));
    }

    #[test]
    fn arming_again_replaces_the_target() {
        let mut run_to = RunTo::default();
        run_to.arm(AtCount(5));
        run_to.arm(AtCount(9));
        assert_eq!(run_to.target(), Some(AtCount(9)));
    }
}
