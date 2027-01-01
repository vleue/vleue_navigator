use crate::{NavMesh, Path};
use bevy::math::Vec2;

/// A directed shortcut between two navigable points in mesh coordinates.
///
/// Include the reverse link as well for bidirectional travel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavMeshLink {
    /// Point at which the agent leaves the mesh.
    pub entry: Vec2,
    /// Point at which the agent resumes walking.
    pub exit: Vec2,
}

/// One part of a route returned by [`NavMesh::path_with_links`].
#[derive(Debug, PartialEq)]
pub enum PathSegment {
    /// Follow a normal Polyanya path on the mesh.
    Walk(Path),
    /// Traverse a directed link, for example by jumping down a ledge.
    Link(NavMeshLink),
}

/// A route with explicit transitions between walking and following a link.
#[derive(Debug, PartialEq)]
pub struct LinkedPath {
    /// Sum of walking distances and straight-line link lengths.
    pub length: f32,
    /// Segments in traversal order.
    pub segments: Vec<PathSegment>,
}

impl NavMesh {
    /// Find the shortest route using zero or more directed links.
    ///
    /// Coordinates are local to the mesh, as in [`Self::path`]. Links with
    /// endpoints outside the mesh are ignored. This synchronous search is for
    /// small sets of links: it may perform O(n²) ordinary path queries.
    pub fn path_with_links(
        &self,
        from: Vec2,
        to: Vec2,
        links: &[NavMeshLink],
    ) -> Option<LinkedPath> {
        // Dijkstra over the start and the exits of the links. Each edge consists
        // of a walk to the next entry followed by a single link traversal.
        let mut costs = vec![f32::INFINITY; links.len()];
        let mut visited = vec![false; links.len()];
        let mut previous = (0..links.len()).map(|_| None).collect::<Vec<_>>();
        let mut best = f32::INFINITY;
        let mut finish = None;
        let mut current: Option<usize> = None;
        loop {
            let (point, cost) = match current {
                Some(index) => {
                    visited[index] = true;
                    (links[index].exit, costs[index])
                }
                None => (from, 0.0),
            };
            if let Some(walk) = self.path(point, to)
                && cost + walk.length < best
            {
                best = cost + walk.length;
                finish = Some((current, walk));
            }
            for (index, link) in links.iter().enumerate() {
                if visited[index] || cost >= costs[index] {
                    continue;
                }
                let travel = link.entry.distance(link.exit);
                if cost + travel >= best || !self.is_in_mesh(link.exit) {
                    continue;
                }
                let Some(walk) = self.path(point, link.entry) else {
                    continue;
                };
                let candidate = cost + walk.length + travel;
                if candidate < costs[index] && candidate < best {
                    costs[index] = candidate;
                    previous[index] = Some((current, walk));
                }
            }
            current = (0..links.len())
                .filter(|&i| !visited[i] && costs[i] < best)
                .min_by(|&a, &b| costs[a].total_cmp(&costs[b]));
            if current.is_none() {
                break;
            }
        }

        let (mut next, last_walk) = finish?;
        let mut segments = vec![PathSegment::Walk(last_walk)];
        while let Some(index) = next {
            let (parent, walk) = previous[index].take()?;
            segments.push(PathSegment::Link(links[index]));
            segments.push(PathSegment::Walk(walk));
            next = parent;
        }
        segments.reverse();
        Some(LinkedPath {
            length: best,
            segments,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::vec2;

    fn mesh() -> NavMesh {
        NavMesh::from_edge_and_obstacles(
            vec![vec2(0., 0.), vec2(12., 0.), vec2(12., 10.), vec2(0., 10.)],
            vec![
                vec![vec2(3., 1.), vec2(4., 1.), vec2(4., 9.), vec2(3., 9.)],
                vec![vec2(8., 1.), vec2(9., 1.), vec2(9., 9.), vec2(8., 9.)],
            ],
        )
    }

    #[test]
    fn one_way_links_can_be_chained_but_not_reversed() {
        let mesh = mesh();
        let start = vec2(1., 5.);
        let end = vec2(11., 5.);
        let first = NavMeshLink {
            entry: vec2(2., 5.),
            exit: vec2(5., 5.),
        };
        let second = NavMeshLink {
            entry: vec2(7., 5.),
            exit: vec2(10., 5.),
        };
        let links = [second, first];
        let route = mesh.path_with_links(start, end, &links).unwrap();
        assert_eq!(route.length, 10.0);
        assert_eq!(route.segments[1], PathSegment::Link(first));
        assert_eq!(route.segments[3], PathSegment::Link(second));
        let back = mesh.path_with_links(end, start, &links).unwrap();
        assert!(back.length > route.length);
        assert_eq!(
            back.segments,
            vec![PathSegment::Walk(mesh.path(end, start).unwrap())]
        );
    }

    #[test]
    fn links_bridge_disconnected_islands_in_the_specified_directions() {
        let mesh = NavMesh::from_polyanya_mesh(
            polyanya::Trimesh {
                vertices: vec![
                    vec2(0., 0.),
                    vec2(4., 0.),
                    vec2(0., 4.),
                    vec2(8., 0.),
                    vec2(12., 0.),
                    vec2(8., 4.),
                ],
                triangles: vec![[0, 1, 2], [3, 4, 5]],
            }
            .try_into()
            .unwrap(),
        );
        let a = vec2(1., 1.);
        let b = vec2(9., 1.);
        let forward = NavMeshLink { entry: a, exit: b };
        let reverse = NavMeshLink { entry: b, exit: a };
        assert!(mesh.path(a, b).is_none());
        assert_eq!(mesh.path_with_links(a, b, &[forward]).unwrap().length, 8.);
        assert!(mesh.path_with_links(b, a, &[forward]).is_none());
        assert_eq!(
            mesh.path_with_links(b, a, &[forward, reverse])
                .unwrap()
                .length,
            8.
        );
    }

    #[test]
    fn ordinary_paths_and_unreachable_destinations() {
        let mesh = mesh();
        let start = vec2(1., 5.);
        let end = vec2(1., 7.);
        let invalid = NavMeshLink {
            entry: start,
            exit: vec2(20., 20.),
        };
        for links in [&[][..], &[invalid][..]] {
            let route = mesh.path_with_links(start, end, links).unwrap();
            assert_eq!(route.length, 2.);
            assert_eq!(
                route.segments,
                vec![PathSegment::Walk(mesh.path(start, end).unwrap())]
            );
            assert!(mesh.path_with_links(start, invalid.exit, links).is_none());
        }
    }
}
