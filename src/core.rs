#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ev {
    Down,
    Up,
    Repeat,
}

struct Pair<K> {
    a: K,
    b: K,
    a_down: bool,
    b_down: bool,
}

pub struct SnapTap<K> {
    pairs: Vec<Pair<K>>,
}

impl<K: Copy + PartialEq> SnapTap<K> {
    pub fn new(pairs: &[(K, K)]) -> Self {
        let pairs = pairs
            .iter()
            .map(|&(a, b)| Pair {
                a,
                b,
                a_down: false,
                b_down: false,
            })
            .collect();
        Self { pairs }
    }

    /// Forgets all held keys, e.g. after the devices they came from went away.
    pub fn reset(&mut self) {
        for p in &mut self.pairs {
            p.a_down = false;
            p.b_down = false;
        }
    }

    /// Returns the events to emit, in order.
    pub fn handle(&mut self, key: K, ev: Ev) -> [Option<(K, Ev)>; 2] {
        let found = self.pairs.iter_mut().find_map(|p| {
            if p.a == key {
                Some((p, true))
            } else if p.b == key {
                Some((p, false))
            } else {
                None
            }
        });
        let Some((pair, is_a)) = found else {
            return [Some((key, ev)), None];
        };

        let (self_down, other_down, other) = if is_a {
            (&mut pair.a_down, pair.b_down, pair.b)
        } else {
            (&mut pair.b_down, pair.a_down, pair.a)
        };

        match ev {
            Ev::Down if !*self_down => {
                *self_down = true;
                if other_down {
                    [Some((other, Ev::Up)), Some((key, Ev::Down))]
                } else {
                    [Some((key, Ev::Down)), None]
                }
            }
            // A down while already held is a key repeat.
            Ev::Down | Ev::Repeat => {
                if other_down {
                    [None, None]
                } else {
                    [Some((key, Ev::Repeat)), None]
                }
            }
            Ev::Up => {
                *self_down = false;
                [Some((key, Ev::Up)), other_down.then_some((other, Ev::Down))]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u8 = 1;
    const D: u8 = 2;
    const W: u8 = 3;
    const S: u8 = 4;
    const X: u8 = 9;

    fn tap() -> SnapTap<u8> {
        SnapTap::new(&[(A, D), (W, S)])
    }

    fn out(r: [Option<(u8, Ev)>; 2]) -> Vec<(u8, Ev)> {
        r.into_iter().flatten().collect()
    }

    #[test]
    fn unpaired_passes_through() {
        let mut t = tap();
        assert_eq!(out(t.handle(X, Ev::Down)), [(X, Ev::Down)]);
        assert_eq!(out(t.handle(X, Ev::Repeat)), [(X, Ev::Repeat)]);
        assert_eq!(out(t.handle(X, Ev::Up)), [(X, Ev::Up)]);
    }

    #[test]
    fn opposing_key_releases_and_restores() {
        let mut t = tap();
        assert_eq!(out(t.handle(A, Ev::Down)), [(A, Ev::Down)]);
        assert_eq!(out(t.handle(D, Ev::Down)), [(A, Ev::Up), (D, Ev::Down)]);
        assert_eq!(out(t.handle(D, Ev::Up)), [(D, Ev::Up), (A, Ev::Down)]);
        assert_eq!(out(t.handle(A, Ev::Up)), [(A, Ev::Up)]);
    }

    #[test]
    fn repeat_suppressed_only_while_opposing_held() {
        let mut t = tap();
        t.handle(A, Ev::Down);
        assert_eq!(out(t.handle(A, Ev::Repeat)), [(A, Ev::Repeat)]);
        assert_eq!(out(t.handle(A, Ev::Down)), [(A, Ev::Repeat)]);
        t.handle(D, Ev::Down);
        assert_eq!(out(t.handle(A, Ev::Repeat)), []);
        assert_eq!(out(t.handle(A, Ev::Down)), []);
    }

    #[test]
    fn reset_forgets_held_keys() {
        let mut t = tap();
        t.handle(A, Ev::Down);
        t.reset();
        assert_eq!(out(t.handle(D, Ev::Down)), [(D, Ev::Down)]);
        assert_eq!(out(t.handle(D, Ev::Up)), [(D, Ev::Up)]);
    }

    #[test]
    fn pairs_are_independent() {
        let mut t = tap();
        t.handle(W, Ev::Down);
        assert_eq!(out(t.handle(A, Ev::Down)), [(A, Ev::Down)]);
        assert_eq!(out(t.handle(D, Ev::Down)), [(A, Ev::Up), (D, Ev::Down)]);
        assert_eq!(out(t.handle(W, Ev::Repeat)), [(W, Ev::Repeat)]);
    }
}
