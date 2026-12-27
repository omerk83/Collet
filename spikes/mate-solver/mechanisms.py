"""Test mechanisms shared by both spikes (ADR-0047).

A body is a list of joints' frames; a joint ties a frame of one body to a frame of another.
A frame is (origin, axis) in the body's own coordinates. Body 0 is fixed. `start` is (x, y, z, turn about Z in
degrees) of each free body, near but not at a solution, so the solver has something to do.

revolute   = concentric + coincident end faces
slider     = coincident line-line + coincident plane-plane (modelled here as prismatic)
fixed      = lock
"""


def revolute(a, pa, b, pb, axis=(0.0, 0.0, 1.0)):
    return ("revolute", a, pa, b, pb, axis)


# name: (number of bodies, joints, start poses, expected degrees of freedom, expected state)
def four_bar():
    # Ground pivots at (0,0) and (100,0); crank 40, coupler 120, rocker 80.
    crank, coupler, rocker = 1, 2, 3
    return (
        4,
        [
            revolute(0, (0, 0, 0), crank, (0, 0, 0)),
            revolute(crank, (40, 0, 0), coupler, (0, 0, 0)),
            revolute(coupler, (120, 0, 0), rocker, (80, 0, 0)),
            revolute(rocker, (0, 0, 0), 0, (100, 0, 0)),
        ],
        {crank: (3, 2, 1, 85), coupler: (2, 43, -2, 25), rocker: (102, 2, 1, 75)},
        1,
        "solved",
    )


MECHANISMS = {
    "hinge": (2, [revolute(0, (10, 0, 0), 1, (0, 0, 0))], {1: (30, 5, 7, 20)}, 1, "solved"),
    "two hinges, same axis": (
        2,
        [revolute(0, (10, 0, 0), 1, (0, 0, 0)), revolute(0, (10, 0, 0), 1, (0, 0, 0))],
        {1: (30, 5, 7, 20)},
        1,
        "redundant",
    ),
    "two hinges, 5 mm apart": (
        2,
        [revolute(0, (10, 0, 0), 1, (0, 0, 0)), revolute(0, (15, 0, 0), 1, (0, 0, 0))],
        {1: (30, 5, 7, 20)},
        0,
        "conflicting",
    ),
    "four-bar": four_bar(),
}
