//! Input buffering, mouse look smoothing, scroll wheel accumulation,
//! multi-source held-key tracking, and 8-slot radial menu absorbed from `horizon-client-input`.

pub mod held;
pub mod input_queue;
pub mod mouse;
pub mod radial;

pub use held::{HeldActions, InputSource};
pub use input_queue::{ClickQueue, HotbarQueue, InputQueue, QueueLimits};
pub use mouse::{LookOptions, MouseLook, ScrollWheelHandler, SmoothDouble};
pub use radial::{QuickAction, RadialMenu, SLOTS as RADIAL_SLOTS, Tilt};
