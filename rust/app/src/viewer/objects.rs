use look::scene::{Bounds, CompiledScene};
use std::collections::HashMap;

pub(super) struct Object {
    pub name: String,
    pub number: usize,
    pub depth: usize,
    pub parent: Option<usize>,
    pub instance: Option<usize>,
    pub folded: bool,
    end: usize,
    total: usize,
    shown: usize,
    selected: usize,
}

impl Object {
    pub fn branch(&self, index: usize) -> bool {
        self.end > index + 1
    }

    pub fn eye(&self) -> Eye {
        match self.shown {
            0 => Eye::Hidden,
            n if n == self.total => Eye::Visible,
            _ => Eye::Mixed,
        }
    }

    pub fn selection(&self) -> Selection {
        match self.selected {
            0 => Selection::None,
            n if n == self.total => Selection::Full,
            _ => Selection::Partial,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Eye {
    Visible,
    Hidden,
    Mixed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Selection {
    None,
    Partial,
    Full,
}

#[derive(Clone, Copy)]
struct Visibility {
    subtree: bool,
    body: bool,
}

impl Visibility {
    const SHOWN: Self = Self {
        subtree: true,
        body: true,
    };
    const HIDDEN: Self = Self {
        subtree: false,
        body: false,
    };
}

struct Solo {
    target: Option<usize>,
    saved: Vec<Visibility>,
}

#[derive(Default)]
pub(super) struct Objects {
    pub nodes: Vec<Object>,
    pub has_selection: bool,
    enabled: Vec<Visibility>,
    rows_by_instance: Vec<usize>,
    solo: Option<Solo>,
    pub visible: Vec<bool>,
    pub marked: Vec<bool>,
}

impl Objects {
    pub fn from_scene(scene: &CompiledScene, mesh_file: bool) -> Self {
        let flat_name = if mesh_file { "Mesh" } else { "Object" };
        let mut result = Self {
            rows_by_instance: vec![0; scene.instances.len()],
            visible: vec![true; scene.instances.len()],
            marked: vec![false; scene.instances.len()],
            ..Self::default()
        };
        if scene.assembly.is_empty() {
            for i in 0..scene.instances.len() {
                result.add(flat_name.into(), None, Some(i));
            }
        } else {
            let mut keep: Vec<_> = scene
                .assembly
                .iter()
                .map(|node| node.instance.is_some())
                .collect();
            for (index, node) in scene.assembly.iter().enumerate().rev() {
                if keep[index]
                    && let Some(parent) = node.parent
                {
                    keep[parent] = true;
                }
            }
            let root = scene.assembly.len();
            let mut children = vec![Vec::new(); root + 1];
            for (index, node) in scene.assembly.iter().enumerate() {
                if keep[index] {
                    children[node.parent.unwrap_or(root)].push(index);
                }
            }
            let name = |index: usize| match scene.assembly[index].name.trim() {
                "" => flat_name,
                name => name,
            };
            for siblings in &mut children {
                siblings.sort_by_cached_key(|&index| name(index).to_lowercase());
            }
            let mut pending = children[root]
                .iter()
                .rev()
                .map(|&index| (index, None))
                .collect::<Vec<_>>();
            while let Some((index, parent)) = pending.pop() {
                let row = result.nodes.len();
                result.add(name(index).into(), parent, scene.assembly[index].instance);
                pending.extend(
                    children[index]
                        .iter()
                        .rev()
                        .map(|&child| (child, Some(row))),
                );
            }
        }
        let mut counts = HashMap::new();
        for node in &mut result.nodes {
            let count = counts.entry((node.parent, node.name.as_str())).or_insert(0);
            *count += 1;
            node.number = *count;
        }
        for i in (0..result.nodes.len()).rev() {
            if let Some(parent) = result.nodes[i].parent {
                result.nodes[parent].end = result.nodes[parent].end.max(result.nodes[i].end);
                result.nodes[parent].total += result.nodes[i].total;
            }
        }
        result.refresh();
        result
    }

    fn add(&mut self, name: String, parent: Option<usize>, instance: Option<usize>) {
        let index = self.nodes.len();
        if let Some(i) = instance {
            self.rows_by_instance[i] = index;
        }
        self.nodes.push(Object {
            name,
            number: 1,
            depth: parent.map_or(0, |p| self.nodes[p].depth + 1),
            parent,
            instance,
            folded: parent.is_some(),
            end: index + 1,
            total: usize::from(instance.is_some()),
            shown: 0,
            selected: 0,
        });
        self.enabled.push(Visibility::SHOWN);
    }

    pub fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        let mut index = 0;
        std::iter::from_fn(move || {
            let node = self.nodes.get(index)?;
            let row = index;
            index = if node.folded { node.end } else { index + 1 };
            Some(row)
        })
    }

    pub fn bounds(&self, scene: &CompiledScene, row: usize) -> Bounds {
        let mut bounds = Bounds::empty();
        for index in self.nodes[row..self.nodes[row].end]
            .iter()
            .filter_map(|node| node.instance)
        {
            let instance = &scene.instances[index];
            bounds.include_transformed(
                &scene.geometries[instance.geometry].bounds,
                instance.transform,
            );
        }
        bounds
    }

    pub fn select(&mut self, row: Option<usize>, additive: bool) {
        if !additive || row.is_none() {
            self.marked.fill(false);
        }
        if let Some(row) = row {
            let select = !additive || self.nodes[row].selection() != Selection::Full;
            for node in &self.nodes[row..self.nodes[row].end] {
                if let Some(i) = node.instance {
                    self.marked[i] = select;
                }
            }
        }
        self.has_selection = self.marked.contains(&true);
        self.refresh();
    }

    pub fn pick(
        &mut self,
        instance: Option<usize>,
        additive: bool,
        deepest: bool,
    ) -> Option<usize> {
        let row = instance
            .and_then(|instance| self.rows_by_instance.get(instance))
            .map(|&row| if deepest { row } else { self.pick_branch(row) });
        self.select(row, additive);
        row
    }

    fn pick_branch(&self, mut row: usize) -> usize {
        let mut target = row;
        while let Some(parent) = self.nodes[row].parent {
            let node = &self.nodes[parent];
            if self.nodes[parent + 1].end < node.end || node.instance.is_some() {
                target = row;
            }
            row = parent;
        }
        if self.nodes[0].end < self.nodes.len() {
            target = row;
        }
        target
    }

    pub fn hide_selection(&mut self) {
        self.set_selection_visible(false);
        self.refresh();
    }

    pub fn show_all_or_solo(&mut self) {
        if self.solo.is_some() || self.visible.contains(&false) {
            self.solo = None;
            self.enabled.fill(Visibility::SHOWN);
        } else if self.has_selection && self.marked.contains(&false) {
            self.begin_solo(None);
            for (node, visibility) in self.nodes.iter().zip(&mut self.enabled) {
                if let Some(i) = node.instance {
                    visibility.body = self.marked[i];
                }
            }
        }
        self.refresh();
    }

    fn begin_solo(&mut self, target: Option<usize>) {
        let saved = self
            .solo
            .take()
            .map_or_else(|| self.enabled.clone(), |active| active.saved);
        self.solo = Some(Solo { target, saved });
    }

    pub fn display_row(&self, selection: usize) -> Option<usize> {
        self.rows().position(|row| {
            row == selection
                || self.nodes[row].folded && (row..self.nodes[row].end).contains(&selection)
        })
    }

    pub fn toggle_eye(&mut self, row: usize, solo: bool) {
        if solo {
            if self
                .solo
                .as_ref()
                .is_some_and(|active| active.target == Some(row))
            {
                self.enabled = self.solo.take().unwrap().saved;
            } else {
                self.begin_solo(Some(row));
                self.enabled.fill(Visibility::HIDDEN);
                self.enabled[row..self.nodes[row].end].fill(Visibility::SHOWN);
                self.enable_ancestors(row);
            }
        } else {
            let enable = self.nodes[row].eye() == Eye::Hidden;
            if self.nodes[row].selection() != Selection::None {
                self.set_selection_visible(enable);
            } else {
                self.set_visible(row, enable);
            }
        }
        self.refresh();
    }

    fn set_selection_visible(&mut self, enabled: bool) {
        let mut row = 0;
        while let Some(node) = self.nodes.get(row) {
            let end = node.end;
            match node.selection() {
                Selection::None => row = end,
                Selection::Full => {
                    self.set_visible(row, enabled);
                    row = end;
                }
                Selection::Partial => {
                    if node.instance.is_some_and(|i| self.marked[i]) {
                        self.enabled[row].body = enabled;
                        if enabled {
                            self.enabled[row].subtree = true;
                            self.enable_ancestors(row);
                        }
                    }
                    row += 1;
                }
            }
        }
    }

    fn set_visible(&mut self, row: usize, enabled: bool) {
        if enabled {
            if self.enabled[row].subtree
                && self.nodes[row].eye() == Eye::Hidden
                && self.nodes[row].total > 0
            {
                self.enabled[row..self.nodes[row].end].fill(Visibility::SHOWN);
            }
            self.enable_ancestors(row);
            self.enabled[row].body = true;
        }
        self.enabled[row].subtree = enabled;
    }

    fn enable_ancestors(&mut self, row: usize) {
        let mut parent = self.nodes[row].parent;
        while let Some(row) = parent {
            self.enabled[row].subtree = true;
            parent = self.nodes[row].parent;
        }
    }

    fn refresh(&mut self) {
        let mut visible = Vec::with_capacity(self.nodes.len());
        for (row, node) in self.nodes.iter_mut().enumerate() {
            let open = self.enabled[row].subtree && node.parent.is_none_or(|p| visible[p]);
            visible.push(open);
            node.shown = 0;
            node.selected = 0;
            if let Some(i) = node.instance {
                let show = open && self.enabled[row].body;
                self.visible[i] = show;
                node.shown = usize::from(show);
                node.selected = usize::from(self.marked[i]);
            }
        }
        for i in (0..self.nodes.len()).rev() {
            if let Some(parent) = self.nodes[i].parent {
                self.nodes[parent].shown += self.nodes[i].shown;
                self.nodes[parent].selected += self.nodes[i].selected;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_assembly_hides_and_solos_only_the_selected_parts() {
        let mut tree = Objects {
            rows_by_instance: vec![0; 3],
            visible: vec![true; 3],
            marked: vec![false; 3],
            ..Objects::default()
        };
        tree.add("Assembly".into(), None, None);
        tree.add("First".into(), Some(0), Some(0));
        tree.add("Second".into(), Some(0), Some(1));
        tree.add("Outside".into(), None, Some(2));
        tree.nodes[0].end = 3;
        tree.nodes[0].total = 2;
        tree.refresh();
        tree.select(Some(0), false);
        tree.select(Some(1), true);
        assert!(tree.nodes[0].selection() == Selection::Partial);
        assert_eq!(tree.marked, [false, true, false]);
        tree.hide_selection();
        assert_eq!(tree.visible, [true, false, true]);
        tree.show_all_or_solo();
        assert_eq!(tree.visible, [true, true, true]);
        tree.show_all_or_solo();
        assert_eq!(tree.visible, [false, true, false]);
        tree.show_all_or_solo();
        assert_eq!(tree.visible, [true, true, true]);
        tree.select(Some(1), true);
        assert!(tree.nodes[0].selection() == Selection::Full);
    }

    #[test]
    fn switching_solo_restores_the_original_visibility() {
        let mut tree = Objects {
            rows_by_instance: vec![0; 3],
            visible: vec![true; 3],
            marked: vec![false; 3],
            ..Objects::default()
        };
        tree.add("First".into(), None, Some(0));
        tree.add("Second".into(), None, Some(1));
        tree.add("Third".into(), None, Some(2));
        tree.refresh();
        tree.toggle_eye(0, false);
        assert_eq!(tree.visible, [false, true, true]);
        tree.toggle_eye(0, true);
        assert_eq!(tree.visible, [true, false, false]);
        tree.toggle_eye(1, true);
        assert_eq!(tree.visible, [false, true, false]);
        tree.toggle_eye(1, true);
        assert_eq!(tree.visible, [false, true, true]);
        assert!(tree.solo.is_none());
    }

    #[test]
    fn eye_uses_the_clicked_state_for_the_selection() {
        let mut tree = Objects {
            rows_by_instance: vec![0; 3],
            visible: vec![true; 3],
            marked: vec![false; 3],
            ..Objects::default()
        };
        for i in 0..3 {
            tree.add("Object".into(), None, Some(i));
        }
        tree.refresh();
        tree.toggle_eye(1, false);
        tree.select(Some(0), false);
        tree.select(Some(1), true);
        tree.toggle_eye(1, false);
        assert_eq!(tree.visible, [true, true, true]);
        tree.toggle_eye(0, false);
        assert_eq!(tree.visible, [false, false, true]);
    }
}
