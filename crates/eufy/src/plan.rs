//! Le plan à montrer : les contours des pièces, tirés des cases de la carte, et la place de
//! l'aspirateur et de sa base.
//!
//! Chez l'aspirateur, les distances montent vers le haut et les angles tournent à l'envers
//! d'une montre. Sur un plan, tout part du coin en haut à gauche.

use std::collections::BTreeMap;

use genkano_model::DeviceId;

use crate::map::{Ground, Outline, Pose, Rooms};

/// Autour des pièces, pour qu'une base contre un mur reste sur le plan.
const MARGIN_CM: i64 = 20;
/// Un contour plus petit est une case égarée, pas un mur.
const SMALLEST_CM2: i64 = 1_500;
/// Genkano accepte 5 000 coins par plan.
const MAX_CORNERS: usize = 4_000;
/// Les numéros de pièces tiennent sur six bits.
const IDS: usize = 64;

/// Un coin, en colonnes et en lignes de cases.
type Corner = (usize, usize);
/// Un endroit du plan, en centimètres depuis le haut à gauche.
type Place = (u32, u32);

/// Une pièce du plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    /// Son numéro chez l'aspirateur.
    pub room: u32,
    /// Son nom.
    pub name: String,
    /// Ses contours : le premier tour, puis ce qui en est retiré.
    pub outline: Vec<Vec<Place>>,
}

/// Le plan d'un aspirateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// L'aspirateur.
    pub device: DeviceId,
    /// En centimètres, comme la hauteur.
    pub width: u32,
    /// Sa hauteur.
    pub height: u32,
    /// Ses pièces.
    pub shapes: Vec<Shape>,
}

/// Un repère du plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// La base, et non l'aspirateur.
    pub base: bool,
    /// Où il est.
    pub at: Place,
    /// Vers où il regarde, en degrés depuis le haut, dans le sens d'une montre.
    pub heading: u16,
}

/// Comment passer de la carte de l'aspirateur au plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    /// Le coin en haut à gauche, chez l'aspirateur.
    left: i64,
    top: i64,
    width: i64,
    height: i64,
    /// Quarts de tour, dans le sens d'une montre.
    turns: u8,
}

impl Frame {
    fn place(self, (x, y): (i64, i64)) -> Option<Place> {
        let (right, down) = (x - self.left, self.top - y);
        if !(0..=self.width).contains(&right) || !(0..=self.height).contains(&down) {
            return None;
        }
        let (right, down) = match self.turns {
            1 => (self.height - down, right),
            2 => (self.width - right, self.height - down),
            3 => (down, self.width - right),
            _ => (right, down),
        };
        Some((u32::try_from(right).ok()?, u32::try_from(down).ok()?))
    }

    /// Un repère, s'il est sur le plan. Les angles sont en centièmes de radian.
    pub(crate) fn mark(self, Pose { x, y, turned }: Pose, base: bool) -> Option<Mark> {
        // 100 π centièmes de radian font 180 degrés.
        let degrees = (turned * 18_000 + 15_708).div_euclid(31_416);
        let heading = (90 - degrees + 90 * i64::from(self.turns)).rem_euclid(360);
        Some(Mark { base, at: self.place((x, y))?, heading: u16::try_from(heading).ok()? })
    }
}

/// Dessine les pièces connues. `None` si la carte et les pièces ne vont pas ensemble.
pub(crate) fn draw(
    device: DeviceId,
    outline: &Outline,
    rooms: &Rooms,
    ground: Option<&Ground>,
) -> Option<(Plan, Frame)> {
    if !outline.suits(rooms.map) {
        return None;
    }
    let boxes = boxes(outline);
    let drawn: Vec<_> = rooms
        .all
        .iter()
        .filter_map(|room| {
            let bounds = (*boxes.get(usize::try_from(room.id).ok()?)?)?;
            Some((room, rings(outline, room.id, bounds)))
        })
        .filter(|(_, rings)| !rings.is_empty())
        .collect();
    let corners = || drawn.iter().flat_map(|(_, rings)| rings).flatten();
    let resolution = outline.resolution;
    // Une case est autour du point qu'elle donne.
    let across = |column: usize| outline.origin.0 - resolution / 2 + i64::try_from(column).unwrap_or(0) * resolution;
    let up = |row: usize| outline.origin.1 - resolution / 2 + i64::try_from(row).unwrap_or(0) * resolution;
    let left = across(corners().map(|corner| corner.0).min()?) - MARGIN_CM;
    let right = across(corners().map(|corner| corner.0).max()?) + MARGIN_CM;
    let bottom = up(corners().map(|corner| corner.1).min()?) - MARGIN_CM;
    let top = up(corners().map(|corner| corner.1).max()?) + MARGIN_CM;
    let ground = ground.filter(|ground| outline.suits(ground.map));
    let turns = ground.map_or(0, |ground| ground.turns);
    let frame = Frame { left, top, width: right - left, height: top - bottom, turns };

    // Un escalier de cases devient une droite. Un très grand plan perd plus de détails.
    let mut slack = 1.0;
    let simple = loop {
        let simple: Vec<Vec<_>> =
            drawn.iter().map(|(_, rings)| rings.iter().map(|ring| straight(ring, slack)).collect()).collect();
        if simple.iter().flatten().map(Vec::len).sum::<usize>() <= MAX_CORNERS {
            break simple;
        }
        slack *= 2.0;
    };
    let shapes = drawn.iter().zip(simple).map(|((room, _), rings)| {
        let placed = |ring: Vec<Corner>| {
            ring.into_iter().filter_map(|(column, row)| frame.place((across(column), up(row)))).collect()
        };
        Shape { room: room.id, name: room.name.clone(), outline: rings.into_iter().map(placed).collect() }
    });
    let sides = if turns.is_multiple_of(2) { (frame.width, frame.height) } else { (frame.height, frame.width) };
    let (width, height) = (u32::try_from(sides.0).ok()?, u32::try_from(sides.1).ok()?);
    Some((Plan { device, width, height, shapes: shapes.collect() }, frame))
}

/// Les premières et dernières colonnes et lignes d'une pièce.
type Bounds = (Corner, Corner);

/// Où est chaque pièce, pour ne lire ensuite que ses cases.
fn boxes(outline: &Outline) -> [Option<Bounds>; IDS] {
    let mut boxes = [None; IDS];
    for (row, cells) in outline.cells.chunks_exact(outline.width).enumerate() {
        for (column, cell) in cells.iter().enumerate() {
            let Some(known) = boxes.get_mut(usize::from(cell >> 2)) else { continue };
            let ((left, top), (right, bottom)) = known.unwrap_or(((column, row), (column, row)));
            *known = Some(((left.min(column), top.min(row)), (right.max(column), bottom.max(row))));
        }
    }
    boxes
}

/// Les contours d'une pièce : chaque bord entre une case à elle et une autre, mis bout à bout.
fn rings(outline: &Outline, id: u32, ((left, top), (right, bottom)): Bounds) -> Vec<Vec<Corner>> {
    let inside = |column: Option<usize>, row: Option<usize>| {
        column.zip(row).is_some_and(|(column, row)| outline.holds(column, row) == Some(id))
    };
    // D'un coin, un ou deux bords partent. La pièce est toujours du même côté.
    let mut edges: BTreeMap<Corner, Vec<Corner>> = BTreeMap::new();
    for row in top..=bottom {
        for column in left..=right {
            if !inside(Some(column), Some(row)) {
                continue;
            }
            let mut edge = |from: Corner, to: Corner| edges.entry(from).or_default().push(to);
            if !inside(Some(column), row.checked_sub(1)) {
                edge((column, row), (column + 1, row));
            }
            if !inside(Some(column + 1), Some(row)) {
                edge((column + 1, row), (column + 1, row + 1));
            }
            if !inside(Some(column), Some(row + 1)) {
                edge((column + 1, row + 1), (column, row + 1));
            }
            if !inside(column.checked_sub(1), Some(row)) {
                edge((column, row + 1), (column, row));
            }
        }
    }
    // Un coin entre deux bords de même direction n'en est pas un.
    let aligned = |a: Corner, b: Corner, c: Corner| (a.0 == b.0 && b.0 == c.0) || (a.1 == b.1 && b.1 == c.1);
    let mut rings = Vec::new();
    while let Some((&start, _)) = edges.first_key_value() {
        let mut ring: Vec<Corner> = Vec::new();
        let mut at = start;
        while let Some(all) = edges.get_mut(&at) {
            // Deux pièces qui se touchent par un coin : chacun de ces bords sert une fois.
            let Some(next) = all.pop() else { break };
            if all.is_empty() {
                edges.remove(&at);
            }
            if let [.., before, last] = ring[..]
                && aligned(before, last, at)
            {
                ring.pop();
            }
            ring.push(at);
            at = next;
            if at == start {
                break;
            }
        }
        if let [.., before, last] = ring[..]
            && aligned(before, last, start)
        {
            ring.pop();
        }
        if ring.len() >= 4 && surface(&ring) * outline.resolution * outline.resolution >= SMALLEST_CM2 {
            rings.push(ring);
        }
    }
    rings
}

/// La surface d'un contour, en cases.
fn surface(ring: &[Corner]) -> i64 {
    let signed = |number: usize| i64::try_from(number).unwrap_or_default();
    let next = ring.iter().cycle().skip(1);
    let double: i64 = ring.iter().zip(next).map(|(a, b)| signed(a.0) * signed(b.1) - signed(b.0) * signed(a.1)).sum();
    double.abs() / 2
}

/// Garde les coins qui s'écartent de plus de `slack` cases d'une droite (Douglas et Peucker).
fn straight(ring: &[Corner], slack: f64) -> Vec<Corner> {
    let apart = |a: &Corner, b: &Corner| a.0.abs_diff(b.0).pow(2) + a.1.abs_diff(b.1).pow(2);
    let Some(first) = ring.first() else { return Vec::new() };
    // Un contour fermé se coupe en deux, entre deux coins éloignés.
    let far = (0..ring.len()).max_by_key(|&at| ring.get(at).map_or(0, |corner| apart(first, corner))).unwrap_or(0);
    let closed: Vec<_> = ring.iter().chain([first]).copied().collect();
    let mut kept = vec![false; closed.len()];
    let mut parts = vec![(0, far), (far, ring.len())];
    for at in [0, far] {
        kept[at] = true;
    }
    while let Some((from, to)) = parts.pop() {
        let (a, b) = (closed[from], closed[to]);
        let worst =
            (from + 1..to).map(|at| (at, distance(closed[at], a, b))).max_by(|one, two| one.1.total_cmp(&two.1));
        if let Some((at, away)) = worst
            && away > slack
        {
            kept[at] = true;
            parts.extend([(from, at), (at, to)]);
        }
    }
    let simple: Vec<_> = ring.iter().zip(kept).filter_map(|(corner, kept)| kept.then_some(*corner)).collect();
    // Trop simple pour être une forme : mieux vaut le contour entier.
    if simple.len() < 3 { ring.to_vec() } else { simple }
}

/// La distance d'un point à la droite entre `a` et `b`, en cases.
fn distance(point: Corner, a: Corner, b: Corner) -> f64 {
    let float = |corner: Corner| {
        let float = |number: usize| f64::from(u32::try_from(number).unwrap_or(u32::MAX));
        (float(corner.0), float(corner.1))
    };
    let ((x, y), (ax, ay), (bx, by)) = (float(point), float(a), float(b));
    let length = (bx - ax).hypot(by - ay);
    if length == 0.0 { (x - ax).hypot(y - ay) } else { ((bx - ax) * (ay - y) - (ax - x) * (by - ay)).abs() / length }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::Room;

    /// Une carte dessinée à la main, la première ligne en bas comme chez l'aspirateur.
    fn outline(rows: &[&str]) -> Outline {
        let cells = rows.iter().rev().flat_map(|row| row.bytes()).map(|cell| (cell - b'0') << 2 | 2).collect();
        Outline { map: 8, width: rows[0].len(), resolution: 50, origin: (25, 25), cells }
    }

    fn rooms(all: &[u32]) -> Rooms {
        Rooms { map: 8, all: all.iter().map(|&id| Room { id, name: format!("Pièce {id}") }).collect() }
    }

    fn drawn(rows: &[&str], ground: Option<&Ground>) -> (Plan, Frame) {
        draw(DeviceId::new("robot").unwrap(), &outline(rows), &rooms(&[1, 2, 3]), ground).unwrap()
    }

    fn sorted(mut ring: Vec<Place>) -> Vec<Place> {
        ring.sort_unstable();
        ring
    }

    #[test]
    fn rooms_are_drawn_from_their_cells() {
        // La rangée du haut est la dernière de la carte.
        let (plan, frame) = drawn(&["1111", "1111", "2200", "2200"], None);
        assert_eq!((plan.width, plan.height), (240, 240));
        assert_eq!(plan.shapes.iter().map(|shape| shape.room).collect::<Vec<_>>(), [1, 2]);
        let all: Vec<_> = plan.shapes.into_iter().map(|mut shape| sorted(shape.outline.remove(0))).collect();
        assert_eq!(all[0], [(20, 20), (20, 120), (220, 20), (220, 120)]);
        assert_eq!(all[1], [(20, 120), (20, 220), (120, 120), (120, 220)]);

        // En bas à gauche, tourné vers la droite : zéro radian.
        let mark = frame.mark(Pose { x: 0, y: 0, turned: 0 }, false).unwrap();
        assert_eq!((mark.at, mark.heading), ((20, 220), 90));
        // Un quart de tour à l'envers d'une montre : vers le haut.
        assert_eq!(frame.mark(Pose { x: 0, y: 200, turned: 157 }, false).unwrap().heading, 0);
        assert_eq!(frame.mark(Pose { x: 0, y: 200, turned: -157 }, true).unwrap().heading, 180);
        assert_eq!(frame.mark(Pose { x: 500, y: 0, turned: 0 }, false), None);
    }

    #[test]
    fn a_turned_map_turns_with_its_marks() {
        let ground = Ground { map: 8, turns: 1, base: None };
        let (plan, frame) = drawn(&["1111", "1111", "2200"], Some(&ground));
        assert_eq!((plan.width, plan.height), (190, 240));
        // Le coin en bas à gauche passe en haut à gauche.
        let mark = frame.mark(Pose { x: 0, y: 0, turned: 0 }, false).unwrap();
        assert_eq!((mark.at, mark.heading), ((20, 20), 180));
        let other = Ground { map: 9, ..ground };
        assert_eq!(drawn(&["1111", "1111", "2200"], Some(&other)).0.width, 240);
    }

    #[test]
    fn holes_and_corners_are_kept() {
        let (plan, _) = drawn(&["11111", "10001", "10001", "10001", "11111"], None);
        assert_eq!(plan.shapes[0].outline.iter().map(Vec::len).collect::<Vec<_>>(), [4, 4]);
        // Deux carrés qui se touchent par un coin gardent leurs bords.
        let (plan, _) = drawn(&["1100", "1100", "0011", "0011"], None);
        let corners: usize = plan.shapes[0].outline.iter().map(Vec::len).sum();
        assert_eq!(corners, 8);
        // Une case seule est une erreur de lecture.
        let small =
            Outline { resolution: 20, ..outline(&["111111111", "111111111", "111111111", "000000000", "000020000"]) };
        let (plan, _) = draw(DeviceId::new("robot").unwrap(), &small, &rooms(&[1, 2]), None).unwrap();
        assert_eq!(plan.shapes.len(), 1);
    }

    #[test]
    fn stairs_become_a_line() {
        let rows: Vec<String> = (1..=30).map(|wide| "1".repeat(wide) + &"0".repeat(30 - wide)).collect();
        let rows: Vec<_> = rows.iter().map(String::as_str).collect();
        let (plan, _) = drawn(&rows, None);
        assert!(plan.shapes[0].outline[0].len() <= 5, "{:?}", plan.shapes[0].outline[0]);
    }

    #[test]
    fn rooms_of_another_map_are_not_drawn() {
        let robot = || DeviceId::new("robot").unwrap();
        let other = Rooms { map: 9, ..rooms(&[1]) };
        assert_eq!(draw(robot(), &outline(&["11", "11"]), &other, None), None);
        assert_eq!(draw(robot(), &outline(&["11", "11"]), &rooms(&[5]), None), None);
    }
}
