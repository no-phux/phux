use super::*;
use crate::attach::connection::Connection;
use crate::layout::{Group, LayoutNode, LayoutState, SplitDir, adopt_unarranged_groups, leaves};
use crate::testkit::ScriptSpec;
use phux_protocol::wire::frame::FrameKind;

mod organization;
