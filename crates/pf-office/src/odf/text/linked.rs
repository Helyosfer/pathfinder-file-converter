//! Bağlı çerçeveler (`draw:chain-next-name`): yazı ilk çerçevede durur, sığmayan sıradakine geçer.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use roxmltree::{Node, NodeId};

use super::super::style::Scope;
use super::frame::{edges, Spot};
use super::{plain, Env, Writer};
use crate::xml::NodeExt;
use crate::OfficeError;

/// Bir zincirin çerçeveleri, sırayla.
type Chain<'a> = Rc<Vec<Node<'a, 'a>>>;

/// Çerçeve → zincirin sırası, çerçevenin yeri, zincir.
#[derive(Default)]
pub(super) struct Chains<'a>(HashMap<(Scope, NodeId), (usize, usize, Chain<'a>)>);

fn next<'a>(f: Node<'a, 'a>) -> Option<&'a str> {
    f.kid("text-box")?.attr("chain-next-name")
}

impl<'a> Chains<'a> {
    /// `root` altındaki çerçeveleri bağlar. LibreOffice gibi: zincir kapanmaz, bir çerçeveye tek
    /// çerçeve bağlanır, bağlanan çerçeve boştur ve biri ötekinin içinde değildir.
    pub fn add(&mut self, root: Node<'a, 'a>, scope: Scope) {
        let frames = || {
            root.descendants()
                .filter(|n| n.is_element() && n.local() == "frame")
        };
        if !frames().any(|f| next(f).is_some()) {
            return;
        }
        let mut names = HashMap::new();
        for f in frames().filter(|f| f.kid("text-box").is_some()) {
            names.entry(f.attr("name").unwrap_or("")).or_insert(f);
        }
        let mut after: HashMap<NodeId, Node> = HashMap::new();
        let mut taken = HashSet::new();
        for f in frames() {
            let Some(to) = next(f).and_then(|n| names.get(n).copied()) else {
                continue;
            };
            let empty = to.kid("text-box").is_some_and(|t| {
                plain(t).trim().is_empty() && !t.descendants().any(|d| d.local() == "table")
            });
            let within = |a: Node, b: Node| a.ancestors().any(|x| x == b);
            if !empty || within(f, to) || within(to, f) || !taken.insert(to.id()) {
                continue;
            }
            // Kapanan zincirin son bağı kurulmaz.
            let mut end = to;
            while let Some(n) = after.get(&end.id()) {
                end = *n;
            }
            if end == f {
                taken.remove(&to.id());
                continue;
            }
            after.insert(f.id(), to);
        }
        for f in frames().filter(|f| !taken.contains(&f.id())) {
            let mut list = vec![f];
            while let Some(n) = after.get(&list[list.len() - 1].id()) {
                list.push(*n);
            }
            if list.len() < 2 {
                continue;
            }
            let (id, list) = (self.0.len(), Rc::new(list));
            for (i, f) in list.iter().enumerate() {
                self.0.insert((scope, f.id()), (id, i, list.clone()));
            }
        }
    }
}

/// Çerçevenin zincirdeki yeri.
pub(super) struct Link {
    pub index: usize,
    /// Sonraki çerçevesi var: boyu sabittir.
    pub goes_on: bool,
    /// Zincirin bütün çerçevelerine sığan yazı genişliği.
    pub width: f64,
    /// `pfChain` ayarı.
    pub code: String,
}

impl<'a> Writer<'a> {
    pub(super) fn chained(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        spot: &Spot,
    ) -> Result<Option<Link>, OfficeError> {
        let Some((id, index, list)) = self.linked.0.get(&(env.scope, n.id())).cloned() else {
            return Ok(None);
        };
        let mut width = f64::INFINITY;
        let mut heights = String::new();
        for (i, f) in list.iter().enumerate() {
            let gs = self.graphic(*f, env.scope);
            let r = self.bounds(*f, &gs.own, spot)?;
            let edge = edges(&gs.own, false).1;
            width = width.min(r.w - edge[1] - edge[3]);
            // Büyüyen son çerçevenin boyu içeriğinindir.
            heights += &if i + 1 == list.len() && f.attr("height").is_none() {
                " auto".to_owned()
            } else {
                format!(" {:.2}", (r.h - edge[0] - edge[2]).max(1.0))
            };
        }
        let width = width.max(6.0);
        Ok(Some(Link {
            index,
            goes_on: index + 1 < list.len(),
            width,
            code: format!("{id} {index} {width:.2}{heights}"),
        }))
    }
}
