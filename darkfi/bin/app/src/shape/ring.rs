/* This file is part of DarkFi (https://dark.fi)
 *
 * Copyright (C) 2020-2026 Dyne.org foundation
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as
 * published by the Free Software Foundation, either version 3 of the
 * License, or (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <https://www.gnu.org/licenses/>.
 */

use crate::{
    mesh::Color,
    ui::{ShapeVertex, VectorShape},
};

/// Ring / Outline circle
pub fn create_ring(color: Color, outer_radius: f32, border: f32) -> VectorShape {
    let inner_radius = outer_radius - border;
    let segments = 16;
    let mut shape = VectorShape::new();

    for i in 0..segments {
        let angle = i as f32 / segments as f32 * 2. * std::f32::consts::PI;
        let (sin, cos) = angle.sin_cos();
        // Outer arc vertice
        shape.verts.push(ShapeVertex::from_xy(cos * outer_radius, sin * outer_radius, color));
        // Inner arc vertice
        shape.verts.push(ShapeVertex::from_xy(cos * inner_radius, sin * inner_radius, color));
    }

    // Quad per segment
    for i in 0..segments {
        let j = (i + 1) % segments;
        let outer_i = (2 * i) as u16;
        let inner_i = (2 * i + 1) as u16;
        let outer_j = (2 * j) as u16;
        let inner_j = (2 * j + 1) as u16;
        shape.indices.extend([outer_i, inner_i, outer_j, outer_j, inner_i, inner_j]);
    }

    shape
}
