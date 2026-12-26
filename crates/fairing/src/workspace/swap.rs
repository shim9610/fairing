//! The vertical swap between two tasks (the rail-and-alarm-band structure's destination change).
//!
//! The task left moves `swap_offset` and fades out; the one arriving comes the same distance
//! the other way and fades in (`[motion.rail]`). Unlike a push or a pop the arriving screen is
//! **laid out where it will rest from its first frame** — only its paint is moved, after it is
//! drawn — so its controls take a press at their final place, and the leaving one takes none.
//! Nothing is shielded while it runs: the rail that started the swap can start another.

use super::{Instance, InstanceId, Lifecycle, Task, Workspace, WorkspaceView};
use crate::motion::Animated;
use crate::theme::MotionTokens;
use egui::Rect;

/// A swap under way.
pub(super) struct Swap {
    /// The task left, by its root's key — still among the tasks, drawn fading out.
    pub(super) leaving: Option<InstanceId>,
    /// What stood above the leaving task's root, top first: the first is what was on show, and
    /// is drawn in the root's place. All are destroyed when the swap ends.
    pub(super) popped: Vec<Instance>,
    /// The leaving screen's progress, `0..=1`.
    pub(super) out: Animated<f32>,
    /// The arriving screen's progress, `0..=1`.
    pub(super) inn: Animated<f32>,
    /// `1.0` where the content moves up (the arriving screen comes from below), `-1.0` down.
    pub(super) dir: f32,
}

impl Swap {
    /// The leaving screen's paint offset and opacity; `None` once it is gone.
    pub(super) fn leaving_look(&self, offset: f32) -> Option<(egui::Vec2, f32)> {
        let t = self.out.value();
        (t < 1.0).then(|| (egui::vec2(0.0, -self.dir * offset * t), 1.0 - t))
    }

    /// The arriving screen's paint offset and opacity.
    pub(super) fn arriving_look(&self, offset: f32) -> (egui::Vec2, f32) {
        let t = self.inn.value();
        (egui::vec2(0.0, self.dir * offset * (1.0 - t)), t)
    }
}

/// What a swap arrives at.
pub(crate) enum SwapTarget {
    /// A task already running, by its index.
    Task(usize),
    /// A screen opened as the root of a new task.
    New(Box<Instance>),
}

impl Workspace {
    /// Draw no desktop under the tasks: the structure has none (see [`crate::config::ShellStructure`]).
    pub(crate) fn set_bare(&mut self, bare: bool) {
        self.bare = bare;
    }

    /// Give every screen pushed over a task's root a header strip of `height` with a back
    /// control. 0 for none.
    pub(crate) fn set_deep_header(&mut self, height: f32) {
        self.deep_header = height.max(0.0);
    }

    /// Cut the screens at `clip` as well as at their pane: what of the content is in sight.
    pub(crate) fn set_view_clip(&mut self, clip: Option<Rect>) {
        self.view_clip = clip;
    }

    /// Whether the back control in the screen on show's header strip was pressed this frame.
    pub(super) fn take_back_tap(&mut self) -> bool {
        self.active_task_mut()
            .and_then(Task::top_mut)
            .is_some_and(Instance::take_back)
    }

    /// Whether a swap is under way.
    #[must_use]
    pub fn is_swapping(&self) -> bool {
        self.swap.is_some()
    }

    /// The index of the task whose root is `decl_id`.
    pub(crate) fn task_rooted_at(&self, decl_id: &str) -> Option<usize> {
        self.tasks.iter().position(|t| t.root_id() == Some(decl_id))
    }

    /// Leave the task on show for `target`, swapping vertically. Whatever stood above the leaving
    /// task's root is closed and returned (top first); the root itself stays, stopped.
    ///
    /// A swap already under way is cut short: its arriving screen is dropped where it stands and
    /// the new one starts from the full offset. Nothing is queued.
    pub(crate) fn swap_to(
        &mut self,
        target: SwapTarget,
        dir: f32,
        tokens: &MotionTokens,
    ) -> Vec<(String, InstanceId)> {
        let interrupted = self.swap.is_some();
        self.settle();
        let previous = (self.view == WorkspaceView::Tasks)
            .then(|| self.pane_task_index())
            .flatten();
        if let (SwapTarget::Task(index), Some(prev)) = (&target, previous) {
            if *index == prev {
                return Vec::new();
            }
        }
        let mut popped = Vec::new();
        let mut leaving = None;
        if let Some(task) = previous.and_then(|p| self.tasks.get_mut(p)) {
            if let Some(root) = task.root_id().map(str::to_owned) {
                popped = task.clear_top(&root);
            }
            leaving = super::root_key(task);
            match popped.first_mut() {
                Some(top) => top.queue(Lifecycle::Paused),
                None => {
                    if let Some(top) = task.top_mut() {
                        top.queue(Lifecycle::Paused);
                    }
                }
            }
            for instance in task.iter_mut() {
                instance.queue(Lifecycle::Stopped);
            }
        }
        let closed = popped
            .iter()
            .map(|i| (i.decl_id().to_owned(), i.id()))
            .collect();
        let index = match target {
            SwapTarget::Task(index) => index,
            SwapTarget::New(instance) => {
                self.tasks.push(Task::new(*instance));
                self.tasks.len().saturating_sub(1)
            }
        };
        self.set_pane_task(Some(index));
        if let Some(task) = self.tasks.get_mut(index) {
            task.touch();
        }
        self.view = WorkspaceView::Tasks;
        // No home transition in this structure: the top is resumed at once.
        self.finish_home(false);
        let still = tokens.reduce
            || previous.is_none()
            || (tokens.rail.swap_in.duration.is_zero() && tokens.rail.swap_out.duration.is_zero());
        if still {
            for instance in popped {
                self.bury(instance);
            }
            return closed;
        }
        let mut out = Animated::new(0.0);
        out.to(1.0, tokens.rail.swap_out);
        let mut inn = Animated::new(0.0);
        inn.to(1.0, tokens.rail.swap_in);
        if interrupted {
            // The screen that was arriving is dropped, not animated away a second time.
            out.snap(1.0);
        }
        self.swap = Some(Swap {
            leaving,
            popped,
            out,
            inn,
            dir: if dir < 0.0 { -1.0 } else { 1.0 },
        });
        self.layers_dirty = true;
        closed
    }

    /// Whether a swap under way is drawing an instance `rule` matches: one cleared from above the
    /// leaving root and held until the swap ends, or one in the task being left. Closing it ends
    /// the swap first, so it is not drawn again on its way out.
    pub(super) fn swap_shows(&self, rule: &mut super::lifecycle::CloseRule<'_>) -> bool {
        let Some(swap) = self.swap.as_ref() else {
            return false;
        };
        swap.popped.iter().any(|v| rule.matches(v))
            || swap.leaving.is_some_and(|key| {
                self.tasks
                    .iter()
                    .filter(|task| super::root_key(task) == Some(key))
                    .flat_map(Task::iter)
                    .any(|v| rule.matches(v))
            })
    }

    /// End the swap where it stands.
    pub(super) fn finish_swap(&mut self) {
        let Some(swap) = self.swap.take() else {
            return;
        };
        for instance in swap.popped {
            self.bury(instance);
        }
        self.layers_dirty = true;
    }

    /// Advance the swap; it ends when both halves have.
    pub(super) fn tick_swap(&mut self, dt: f32) {
        let Some(swap) = self.swap.as_mut() else {
            return;
        };
        let out = swap.out.tick(dt);
        let inn = swap.inn.tick(dt);
        if !out && !inn {
            self.finish_swap();
        }
    }
}
