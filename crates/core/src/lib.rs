//! 共用核心：动作、骨骼、跟随逻辑、角色定义。不得依赖任何操作系统 API。
//!
//! 分成两层：
//! - [`Follower`] 和 [`State`] 决定“现在做什么动作、站在哪里”，不知道角色长什么样；
//! - [`Puppet`] 按角色的类型把 [`State`] 变成可以画的 [`Drawing`]。
//!
//! 坐标统一为 y 向上。

mod act;
mod activity;
pub use activity::{Fullscreen, InputActivity};
pub mod biped;
mod character;
mod follower;
mod footprint;
mod idle;
mod keyboard;
pub use keyboard::KeyZone;
pub mod math;
mod outfit;
mod picture;
mod puppet;
pub mod quadruped;
mod reader;
mod rng;
mod state;
mod toy;

pub use act::Act;
pub use character::{builtins, load_dir, Anchor, Category, Character, Look};
pub use follower::{Ball, Follower, Food, MouseSample, Screen};
pub use footprint::{
    sole_shape_for_footwear, FootprintItem, FootprintLibrary, FootprintMark, FootprintShape, PawStamp, TrackLayer,
    TrackSurface,
};
pub use idle::{IdleGroup, IdleMove, IdleMoveSet, MoveLibrary};
pub use outfit::{
    builtin_sets, CoatMode, DrapeAnchor, Facing, Garment, HeadGroup, Limb, Outfit, OutfitSet, Requires, SetLibrary,
    Shape, Slot, Wardrobe, Worn,
};
pub use picture::{PictureFrame, PictureSpec, Placement};
pub use puppet::{Body, Drawing, Puppet};
pub use quadruped::ColorSlot;
pub use reader::LoadError;
pub use rng::Rng;
pub use state::{Gaze, State};
pub use toy::{
    Plaything, Toy, ToyColor, ToyExpr, ToyGeometry, ToyIconView, ToyLibrary, ToyPart, ToyPathCmd, ToyRope, ToySpec,
    ToySpot, ToyStroke, WaveKind,
};

/// 角色画布的大小，单位与骨骼相同。
pub const CANVAS: (f32, f32) = (240.0, 220.0);
/// 角色脚下的地面点在画布上的位置。
pub const ORIGIN: (f32, f32) = (120.0, 58.0);
