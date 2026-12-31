//! Where a picture lies in the window, and how large. Everything counts in real pixels.

use kit::Spring;

/// The middle of the picture seen from the middle of the window, and how many pixels one of the picture takes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

pub const MOST: f32 = 40.0;

/// Where it is on its way from one spot to another. The point under the mouse stays where it is all the way.
pub struct Place {
    from: Spot,
    pub to: Spot,
    way: Spring,
    /// Follows the size of the window until somebody zooms.
    pub fits: bool,
    picture: (f32, f32),
    window: (f32, f32),
}

impl Default for Place {
    fn default() -> Self {
        let spot = Spot { x: 0.0, y: 0.0, zoom: 1.0 };
        Self { from: spot, to: spot, way: Spring::at(1.0), fits: true, picture: (1.0, 1.0), window: (1.0, 1.0) }
    }
}

impl Place {
    /// Small pictures are not blown up.
    pub fn fitting(&self) -> f32 {
        (self.window.0 / self.picture.0).min(self.window.1 / self.picture.1).clamp(0.0001, 1.0)
    }

    pub fn show(&mut self, picture: (usize, usize)) {
        self.picture = (picture.0.max(1) as f32, picture.1.max(1) as f32);
        self.fits = true;
        self.settle(Spot { x: 0.0, y: 0.0, zoom: self.fitting() });
    }

    pub fn room(&mut self, w: f32, h: f32) {
        if self.window == (w, h) {
            return;
        }
        self.window = (w.max(1.0), h.max(1.0));
        let spot = if self.fits { Spot { x: 0.0, y: 0.0, zoom: self.fitting() } } else { self.held(self.to) };
        self.settle(spot);
    }

    fn settle(&mut self, spot: Spot) {
        (self.from, self.to, self.way) = (spot, spot, Spring::at(1.0));
    }

    pub fn now(&self) -> Spot {
        let t = self.way.x.clamp(0.0, 1.0);
        let (a, b) = (self.from, self.to);
        let zoom = a.zoom * (b.zoom / a.zoom).powf(t);
        let part = if (b.zoom - a.zoom).abs() > 1e-6 { (zoom - a.zoom) / (b.zoom - a.zoom) } else { t };
        Spot { x: a.x + (b.x - a.x) * part, y: a.y + (b.y - a.y) * part, zoom }
    }

    fn go(&mut self, to: Spot) {
        self.from = self.now();
        self.to = self.held(to);
        self.way = Spring { x: 0.0, v: 0.0, to: 1.0 };
    }

    /// No edge comes further in than it has to.
    fn held(&self, spot: Spot) -> Spot {
        let most = |picture: f32, window: f32| ((picture * spot.zoom - window) / 2.0).max(0.0);
        let (x, y) = (most(self.picture.0, self.window.0), most(self.picture.1, self.window.1));
        Spot { x: spot.x.clamp(-x, x), y: spot.y.clamp(-y, y), zoom: spot.zoom }
    }

    /// Zooms around a point, seen from the middle of the window.
    pub fn zoom(&mut self, zoom: f32, (px, py): (f32, f32)) {
        let (fit, now) = (self.fitting(), self.now());
        let zoom = zoom.clamp(fit.min(1.0), MOST);
        self.fits = zoom <= fit * 1.0001;
        let grown = zoom / now.zoom;
        self.go(Spot { x: px - (px - now.x) * grown, y: py - (py - now.y) * grown, zoom });
    }

    pub fn fit(&mut self) {
        self.zoom(self.fitting(), (0.0, 0.0));
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let now = self.now();
        self.settle(self.held(Spot { x: now.x + dx, y: now.y + dy, zoom: self.to.zoom }));
    }

    /// Like `pan`, but gliding, for keys.
    pub fn glide(&mut self, dx: f32, dy: f32) {
        self.go(Spot { x: self.to.x + dx, y: self.to.y + dy, zoom: self.to.zoom });
    }

    pub fn is_larger(&self) -> bool {
        self.picture.0 * self.to.zoom > self.window.0 + 0.5 || self.picture.1 * self.to.zoom > self.window.1 + 0.5
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.way.step(dt, 0.22, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(picture: (usize, usize), window: (f32, f32)) -> Place {
        let mut place = Place::default();
        place.room(window.0, window.1);
        place.show(picture);
        place
    }

    fn arrived(place: &mut Place) -> Spot {
        while place.step(0.01) {}
        place.now()
    }

    #[test]
    fn large_ones_fit_and_small_ones_stay_small() {
        assert_eq!(place((4000, 1000), (1000.0, 500.0)).now().zoom, 0.25);
        assert_eq!(place((40, 10), (1000.0, 500.0)).now().zoom, 1.0);
    }

    #[test]
    fn the_point_under_the_mouse_stays() {
        let mut place = place((4000, 3000), (1000.0, 750.0));
        let mouse = (300.0, -120.0);
        let below = |spot: Spot| ((mouse.0 - spot.x) / spot.zoom, (mouse.1 - spot.y) / spot.zoom);
        let before = below(place.now());
        place.zoom(2.0, mouse);
        for _ in 0..6 {
            place.step(0.02);
            let now = below(place.now());
            assert!((now.0 - before.0).abs() < 1.5 && (now.1 - before.1).abs() < 1.5, "{before:?} became {now:?}");
        }
        assert_eq!(arrived(&mut place).zoom, 2.0);
        assert!(!place.fits && place.is_larger());
    }

    #[test]
    fn no_edge_comes_into_the_window() {
        let mut place = place((4000, 3000), (1000.0, 750.0));
        place.zoom(1.0, (0.0, 0.0));
        arrived(&mut place);
        place.pan(9999.0, -9999.0);
        assert_eq!((place.now().x, place.now().y), (1500.0, -1125.0));
        place.zoom(0.0001, (200.0, 200.0));
        assert_eq!(arrived(&mut place), Spot { x: 0.0, y: 0.0, zoom: 0.25 });
        assert!(place.fits);
    }

    #[test]
    fn it_follows_the_window_until_somebody_zooms() {
        let mut place = place((4000, 3000), (1000.0, 750.0));
        place.room(2000.0, 1500.0);
        assert_eq!(place.now().zoom, 0.5);
        place.zoom(1.0, (0.0, 0.0));
        arrived(&mut place);
        place.room(800.0, 600.0);
        assert_eq!(place.now().zoom, 1.0);
    }
}
