| Case | Kernel | Volume mm³ | Rel. error vs closed form | Faces | Valid solid | STEP round trip (vol. rel. / faces) | Mesh watertight | Build ms |
|---|---|---|---|---|---|---|---|---|
| extrude | OCCT 8.0.1 | 7214.602 | 1e-16 | 7 | yes | 4e-15/7f | yes | 1.2 |
| extrude | SMLib C++ 1.0.1 | 7214.602 | 4e-12 | 7 | yes | none | yes | 3.6 |
| extrude | solidcore (SolidCraft 0.41) | 7214.602 | 9e-13 | 7 | yes | 0e+00/7f | yes | 28.7 |
| revolve | OCCT 8.0.1 | 38013.271 | 0e+00 | 6 | yes | 1e-14/6f | yes | 1.1 |
| revolve | SMLib C++ 1.0.1 | 38013.271 | 5e-12 | 6 | yes | none | yes | 4.8 |
| revolve | solidcore (SolidCraft 0.41) | 38013.271 | 8e-12 | 6 | yes | 6e-16/6f | yes | 55.1 |
| sweep3d | OCCT 8.0.1 | 3926.082 | n/a | 3 | yes | 4e-13/3f | yes | 10.2 |
| sweep3d | SMLib C++ 1.0.1 | 3881.504 | n/a | 3 | yes | none | yes | 25.9 |
| sweep3d | solidcore (SolidCraft 0.41) | 3796.377 | n/a | 3 | yes | 1e-11/3f | yes | 748.0 |
| loft-frustum | OCCT 8.0.1 | 21991.149 | 0e+00 | 3 | yes | 5e-13/3f | yes | 1.6 |
| loft-frustum | SMLib C++ 1.0.1 | 21991.149 | 1e-10 | 3 | yes | none | yes | 3.8 |
| loft-frustum | solidcore (SolidCraft 0.41) | 21991.149 | 8e-12 | 3 | yes | 6e-14/3f | yes | 37.6 |
| loft-sq-circle-sq | OCCT 8.0.1 | 35230.489 | n/a | 7 | yes | 8e-16/7f | yes | 5.9 |
| loft-sq-circle-sq | SMLib C++ 1.0.1 | 17862.416 | n/a | 6 | yes | none | yes | 8.6 |
| loft-sq-circle-sq | solidcore (SolidCraft 0.41) | 34599.443 | n/a | 6 | yes | 0e+00/6f | yes | 32.9 |
| fillet-on-boolean | OCCT 8.0.1 | 7173.222 | 3e-16 | 12 | yes | 9e-15/12f | yes | 7.6 |
| fillet-on-boolean | SMLib C++ 1.0.1 | 7173.222 | 1e-11 | 12 | yes | none | yes | 16.2 |
| fillet-on-boolean | solidcore (SolidCraft 0.41) | 7173.222 | 1e-11 | 12 | yes | 6e-16/12f | yes | 270.4 |
| shell | OCCT 8.0.1 | 2620.988 | 3e-16 | 19 | yes | 8e-15/19f | yes | 14.3 |
| shell | SMLib C++ 1.0.1 | 2620.988 | 1e-08 | 19 | yes | none | yes | 63.8 |
| shell | solidcore (SolidCraft 0.41) | 2620.988 | 1e-12 | 19 | yes | 3e-13/19f | yes | 226.6 |
| move-face | OCCT 8.0.1 | 9378.982 | 0e+00 | 12 | yes | 4e-15/12f | yes | 4.6 |
| move-face | SMLib C++ 1.0.1 | unsupported | | | | | | |
| move-face | solidcore (SolidCraft 0.41) | 9378.982 | 9e-13 | 7 | yes | 4e-16/7f | yes | 313.4 |
