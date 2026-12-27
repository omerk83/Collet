"""Spike for the mate solver of ADR-0047: damped Newton on rigid bodies, rank by QR/SVD.

    python spikes/mate-solver/mate_spike.py        (needs numpy)
"""

import numpy as np

from mechanisms import MECHANISMS

SCALE = 100.0  # characteristic length: turns radians into millimetres


def exp_so3(w):
    angle = np.linalg.norm(w)
    if angle < 1e-15:
        return np.eye(3)
    x, y, z = w / angle
    k = np.array([[0, -z, y], [z, 0, -x], [-y, x, 0]])
    return np.eye(3) + np.sin(angle) * k + (1 - np.cos(angle)) * k @ k


def residuals(poses, joints):
    out = []
    for _, a, pa, b, pb, axis in joints:
        (ra, ta), (rb, tb) = poses[a], poses[b]
        out.extend(rb @ np.array(pb, float) + tb - ra @ np.array(pa, float) - ta)  # one point
        out.extend(SCALE * (rb @ np.array(axis) - ra @ np.array(axis)))  # one axis
    return np.array(out)


def moved(poses, free, step):
    out = list(poses)
    for i, b in enumerate(free):
        r, t = poses[b]
        out[b] = (exp_so3(step[6 * i : 6 * i + 3] / SCALE) @ r, t + step[6 * i + 3 : 6 * i + 6])
    return out


def jacobian(poses, joints, free, h=1e-7):
    n = 6 * len(free)
    cols = []
    for j in range(n):
        d = np.zeros(n)
        d[j] = h
        cols.append((residuals(moved(poses, free, d), joints) - residuals(moved(poses, free, -d), joints)) / (2 * h))
    return np.array(cols).T


def pose(x, y, z, turn=0.0):
    return exp_so3(np.array([0.0, 0.0, np.radians(turn)])), np.array([x, y, z], float)


def solve(count, joints, start):
    poses = [pose(*start.get(b, (0, 0, 0))) for b in range(count)]
    free = list(range(1, count))
    damping = 1e-3
    for iteration in range(200):
        r = residuals(poses, joints)
        if np.abs(r).max() < 1e-9:
            break
        jac = jacobian(poses, joints, free)
        step = -np.linalg.solve(jac.T @ jac + damping * np.eye(jac.shape[1]), jac.T @ r)
        trial = moved(poses, free, step)
        if np.linalg.norm(residuals(trial, joints)) < np.linalg.norm(r):
            poses, damping = trial, damping * 0.3
        else:
            damping *= 10
        if damping > 1e12:
            break
    jac = jacobian(poses, joints, free)
    s = np.linalg.svd(jac, compute_uv=False)
    rank = int((s > 1e-6 * s[0]).sum())
    return iteration, np.abs(residuals(poses, joints)).max(), 6 * len(free) - rank, poses


def redundant_joints(count, joints, poses):
    """Joints that add no rank to the ones before them, at the solved poses."""
    free = list(range(1, count))
    out = []
    for n in range(1, len(joints)):
        before = np.linalg.matrix_rank(jacobian(poses, joints[:n], free), tol=1e-4)
        after = np.linalg.matrix_rank(jacobian(poses, joints[: n + 1], free), tol=1e-4)
        if before == after:
            out.append(n)
    return out


if __name__ == "__main__":
    print(f"{'mechanism':26} {'steps':>5} {'worst error':>12} {'DOF':>4}  expected")
    for name, (count, joints, start, dof, state) in MECHANISMS.items():
        steps, error, got, poses = solve(count, joints, start)
        extra = ""
        if state == "redundant":
            extra = f"  redundant joints {redundant_joints(count, joints, poses)}"
        print(f"{name:26} {steps:5} {error:12.2e} {got:4}  {dof} {state}{extra}")
