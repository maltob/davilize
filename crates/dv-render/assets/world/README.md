# World country outlines

`countries-110m.json` and `countries-50m.json` are TopoJSON files from
[world-atlas](https://github.com/topojson/world-atlas) 2.0.2 (ISC licence, see
`LICENSE-world-atlas`), unchanged. They redistribute the
[Natural Earth](https://www.naturalearthdata.com/) 4.1.0 Admin 0 country boundaries at
1:110m and 1:50m, which are in the public domain.

`regions-50m.json` is Natural Earth 4.1's 1:50m admin-1 states and provinces (public
domain) for nine countries, reduced to the names and codes Davilize matches on, with
coordinates rounded to 3 decimals. It was made from `ne_50m_admin_1_states_provinces.geojson`.

Each country has `id` (ISO 3166-1 numeric, as text) and `properties.name`. Davilize draws
them behind maps and colours them for country maps; see `src/world.rs`.

Boundaries follow Natural Earth's de facto view and are not an endorsement of any claim.
