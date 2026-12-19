//! Compiler fixtures: the analyzer must distinguish these actual Rust call paths.
mod access {
    pub mod protected_dispatch {
        pub fn invoke<R>(allowed: bool, callback: impl FnOnce() -> R) -> Option<R> {
            if allowed {
                Some(callback())
            } else {
                None
            }
        }
    }
}
pub fn guarded_only(callback: impl FnOnce()) {
    access::protected_dispatch::invoke(true, callback);
}
pub fn direct_bypass(callback: impl FnOnce()) {
    callback();
}
pub fn bypass_after_a_guard(first: impl FnOnce(), second: impl FnOnce()) {
    access::protected_dispatch::invoke(true, first);
    second();
}
pub fn pointer_bypass(callback: fn()) {
    callback();
}
pub trait Renderer {
    fn draw(&mut self);
}
pub fn virtual_bypass(callback: &mut dyn Renderer) {
    callback.draw();
}
pub fn unreachable_callback(callback: impl FnOnce()) {
    if false {
        callback();
    }
}

fn scale(x: f32) -> f32 {
    x * 2.0
}
pub fn local_math(x: f32) -> f32 {
    let compute = |y| scale(y) + x;
    compute(x)
}
pub fn callback_math(x: f32, callback: &dyn Fn(f32)) -> f32 {
    let compute = |y| {
        callback(y);
        scale(y) + x
    };
    compute(x)
}
pub fn mutating_math(x: f32, output: &mut f32) {
    let mut compute = |y| *output = scale(y) + x;
    compute(x)
}
fn effect_helper(x: f32) -> f32 {
    let _ = std::fs::metadata(".");
    scale(x)
}
pub fn external_math(x: f32) -> f32 {
    let compute = |y| effect_helper(y) + x;
    compute(x)
}

pub fn shared_mutation(x: f32, output: &std::cell::Cell<f32>) {
    let compute = |y| output.set(scale(y) + x);
    compute(x)
}

pub fn duration_value(x: u64) -> std::time::Duration {
    let make = |ms| std::time::Duration::from_millis(ms);
    make(x)
}

pub fn float_value(x: f32) -> f32 {
    let compute = |y: f32| y.abs().mul_add(x, y.max(x)).sqrt();
    compute(x)
}

pub fn float_with_write(x: f32, out: &std::cell::Cell<f32>) -> f32 {
    let compute = |y: f32| {
        out.set(y);
        y.sqrt()
    };
    compute(x)
}

fn make_writer(out: &std::cell::Cell<f32>) -> impl Fn(f32) + '_ {
    move |y| out.set(y)
}
pub fn foreign_closure(x: f32, out: &std::cell::Cell<f32>) {
    let write = make_writer(out);
    write(x)
}

pub enum MaybeCallback {
    Value,
    Action(fn()),
}
pub fn carries_function(x: MaybeCallback) -> MaybeCallback {
    let make = |v| v;
    make(x)
}

pub trait Blend {
    fn mix(self, other: Self, t: f32) -> Self;
    fn store(&self, out: &mut f32);
}
pub fn value_call<T: Blend>(a: T, b: T) -> T {
    a.mix(b, 0.5)
}
pub fn reference_call<T: Blend>(a: &T, out: &mut f32) {
    a.store(out)
}
mod sealed {
    pub trait Closed {
        fn run(&self) -> f32;
    }
}
pub struct Unit;
impl sealed::Closed for Unit {
    fn run(&self) -> f32 {
        1.0
    }
}
pub fn closed_dispatch(x: &dyn sealed::Closed) -> f32 {
    x.run()
}
pub fn resolved_call(x: &Unit) -> f32 {
    sealed::Closed::run(x)
}
