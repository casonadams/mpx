use super::{Direction, LayoutNode};

type Span = [usize; 2];

pub(crate) struct Insertion<'a> {
    pub first: &'a str,
    pub last: &'a str,
    pub direction: Direction,
    pub before: bool,
    pub ratio: Option<f32>,
}

impl Insertion<'_> {
    pub fn apply(&self, node: &mut LayoutNode, tree: LayoutNode) {
        self.insert(node, tree);
    }

    fn insert(&self, node: &mut LayoutNode, tree: LayoutNode) -> Option<(Span, Span)> {
        if let LayoutNode::Split {
            direction,
            ratio,
            left,
            right,
        } = node
        {
            let contains =
                |child: &LayoutNode| child.has_leaf(self.first) && child.has_leaf(self.last);
            let go_left = contains(left);
            if go_left || contains(right) {
                let (target, sibling) = if go_left {
                    (left, right)
                } else {
                    (right, left)
                };
                let (before, after) = self.insert(target, tree)?;
                let other = span(sibling);
                let order = |spans| {
                    if go_left {
                        (spans, other)
                    } else {
                        (other, spans)
                    }
                };
                let (old_left, old_right) = order(before);
                let (new_left, new_right) = order(after);
                if (*ratio - share(*direction, old_left, old_right)).abs() < 0.0001 {
                    *ratio = share(*direction, new_left, new_right);
                }
                return Some((
                    combine(*direction, old_left, old_right),
                    combine(*direction, new_left, new_right),
                ));
            }
        }

        let old = std::mem::replace(node, LayoutNode::leaf(String::new()));
        let (left, right) = if self.before {
            (tree, old)
        } else {
            (old, tree)
        };
        let (ratio, spans) = match self.ratio {
            Some(ratio) => (ratio, None),
            None => {
                let (a, b) = (span(&left), span(&right));
                let original = if self.before { b } else { a };
                (
                    share(self.direction, a, b),
                    Some((original, combine(self.direction, a, b))),
                )
            }
        };
        *node = LayoutNode::Split {
            direction: self.direction,
            ratio,
            left: Box::new(left),
            right: Box::new(right),
        };
        spans
    }
}

fn axis(direction: Direction) -> usize {
    usize::from(direction == Direction::Vertical)
}

fn share(direction: Direction, a: Span, b: Span) -> f32 {
    let i = axis(direction);
    a[i] as f32 / (a[i] + b[i]) as f32
}

fn combine(direction: Direction, a: Span, b: Span) -> Span {
    let i = axis(direction);
    let mut combined = [a[0].max(b[0]), a[1].max(b[1])];
    combined[i] = a[i] + b[i];
    combined
}

fn span(node: &LayoutNode) -> Span {
    match node {
        LayoutNode::Leaf { .. } => [1, 1],
        LayoutNode::Split {
            direction,
            left,
            right,
            ..
        } => combine(*direction, span(left), span(right)),
    }
}
