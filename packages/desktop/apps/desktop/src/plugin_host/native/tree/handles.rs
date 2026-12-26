//! `FileTreeModel` handle bookkeeping behind [`PLUGIN_TREE_HANDLES`]: the per-handle filter state
//! and the closed-handle sets, with their per-VM cap, reaping and memory estimate.

use std::cell::RefCell;
use std::collections::BTreeMap;

use rustc_hash::FxHashMap;

use opencode_plugin_runtime::js::HostCtx;

use super::super::vmx_of;
use crate::App;

/// Per-handle active filter state for `FileTreeModel.SetFilter`.
///
/// Populated lazily only when a handle carries a non-empty filter so ephemeral handles created on
/// each render (such as `DiffDocument.Tree()` or `Workspace.OpenTree()`) never allocate host state
/// or consume entries against the cap.
#[derive(Default)]
pub struct TreeHandleState {
    pub owner: String,
    pub vm: Option<u64>,
    pub filter: String,
}

/// Maximum concurrent non-empty `FileTreeModel.SetFilter` entries retained per live plugin VM.
///
/// Follows the non-evicting per-plugin cap convention in `plugin_host` (e.g. `services/ui.rs`):
/// once full, new distinct filter entries are ignored rather than silently dropping active filters.
pub(super) const MAX_ACTIVE_TREE_FILTERS_PER_VM: usize = 1024;

/// Compact set of explicitly closed `FileTreeModel` handle IDs for a single plugin VM.
///
/// Adjacent IDs coalesce into inclusive `[start, end]` ranges so repeated open/close sequences
/// stay O(1) in memory while preserving exact membership (never reopening a closed handle and
/// never closing an older handle left open out of order) until [`reap_plugin`] tears down the VM.
#[derive(Default)]
pub(super) struct ClosedHandles {
    ranges: BTreeMap<u64, u64>,
}

impl ClosedHandles {
    fn contains(&self, id: u64) -> bool {
        self.ranges.range(..=id).next_back().is_some_and(|(_, &end)| id <= end)
    }

    pub(super) fn insert(&mut self, id: u64) {
        if self.contains(id) {
            return;
        }
        let prev_start = id.checked_sub(1).and_then(|prev| self.ranges.range(..=prev).next_back().filter(|&(_, &end)| end == prev).map(|(&start, _)| start));
        let next_end = id.checked_add(1).and_then(|next| self.ranges.remove(&next));
        self.ranges.insert(prev_start.unwrap_or(id), next_end.unwrap_or(id));
    }

    fn estimated_bytes(&self) -> usize {
        self.ranges.len().saturating_mul(std::mem::size_of::<(u64, u64)>() * 2)
    }
}

pub(super) fn caller_owner(ctx: &HostCtx<'_>) -> Option<(String, u64, u64)> {
    let vmx = vmx_of(ctx)?;
    let vm = vmx.vm.get();
    (vm != 0).then(|| (vmx.half.id.to_string(), vmx.half.instance_id, vm))
}

pub(super) fn is_owner_vm_live(app: &App, plugin: &str, half_instance: u64, vm: u64) -> bool {
    rune::Tracked::untracked(&app.plugins).list.iter().any(|pl| {
        pl.half.id.as_ref() == plugin
            && pl.half.instance_id == half_instance
            && pl.running()
            && pl.adopted_script().is_some_and(|sc| sc.vm_id() == Some(vm))
    })
}

pub(super) fn active_count_for_vm(map: &FxHashMap<u64, TreeHandleState>, owner: &str, vm: u64) -> usize {
    map.values().filter(|st| st.vm == Some(vm) && st.owner == owner).count()
}

fn is_reaped_vm(owner: &str, vm: Option<u64>, plugin: &str, keep_vm: Option<u64>) -> bool {
    owner == plugin && keep_vm.is_none_or(|k| vm != Some(k))
}

pub fn reap_plugin(app: &mut App, plugin: &str, keep_vm: Option<u64>) {
    let has_match = app.kernel.slots.try_untracked(&PLUGIN_TREE_HANDLES).is_some_and(|slot| {
        slot.handles.borrow().values().any(|v| is_reaped_vm(&v.owner, v.vm, plugin, keep_vm))
            || slot.closed.keys().any(|(owner, vm)| is_reaped_vm(owner, Some(*vm), plugin, keep_vm))
    });
    if !has_match { return; }
    let Some(slot) = app.kernel.slots.try_get_mut(&PLUGIN_TREE_HANDLES) else { return };
    let handles = slot.handles.get_mut();
    handles.retain(|_, v| !is_reaped_vm(&v.owner, v.vm, plugin, keep_vm));
    if handles.is_empty() { handles.shrink_to_fit(); }
    slot.closed.retain(|(owner, vm), _| !is_reaped_vm(owner, Some(*vm), plugin, keep_vm));
    if slot.closed.is_empty() { slot.closed.shrink_to_fit(); }
}

pub fn estimated_bytes(app: &App) -> usize {
    let Some(slot) = app.kernel.slots.try_untracked(&PLUGIN_TREE_HANDLES) else { return 0 };
    let map = slot.handles.borrow();
    let mut total = map.capacity().saturating_mul(std::mem::size_of::<u64>() + std::mem::size_of::<TreeHandleState>() + 1);
    total += map.values().map(|st| st.owner.capacity() + st.filter.capacity()).sum::<usize>();
    total += slot.closed.capacity().saturating_mul(std::mem::size_of::<(String, u64)>() + std::mem::size_of::<ClosedHandles>() + 1);
    total + slot.closed.iter().map(|((owner, _), set)| owner.capacity() + set.estimated_bytes()).sum::<usize>()
}

/// Per-window slot holding `FileTreeModel` active filter and closed state (zero `struct App` fields).
#[derive(Default)]
pub struct PluginTreeHandles {
    pub handles: RefCell<FxHashMap<u64, TreeHandleState>>,
    pub(super) closed: FxHashMap<(String, u64), ClosedHandles>,
}

impl PluginTreeHandles {
    pub(super) fn is_closed(&self, id: u64) -> bool {
        self.closed.values().any(|set| set.contains(id))
    }
}

/// Kernel slot storing per-handle `FileTreeModel` filter and closed state.
pub static PLUGIN_TREE_HANDLES: opencode_kernel::Slot<PluginTreeHandles> = opencode_kernel::Slot::new();
