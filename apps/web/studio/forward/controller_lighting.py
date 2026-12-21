"""右手用のスタジオ照明と Principled BSDF を ControllerRender.blend から読む。"""
import json
import sys
from pathlib import Path

import bpy
import numpy as np

name, stick_file, out = sys.argv[sys.argv.index("--") + 1:]


def stick_pivot(path):
    """Touch Plus の motion.center は OBJ の球状の根元とずれる。根元の球を当てはめる。"""
    vertices = np.array([line.split()[1:4] for line in Path(path).read_text().splitlines()
                         if line.startswith("v ")], dtype=float)
    # 右手の軸は X に直交し、天面の傾きは 53 度。頂点列の隙間で根元とキャップを分ける。
    tilt = np.deg2rad(53)
    height = vertices @ [0, np.sin(tilt), -np.cos(tilt)]
    ordered = np.argsort(height)
    split = np.argmax(np.diff(height[ordered])) + 1
    base = vertices[ordered[:split]]
    # |v - c|² = r² を展開し、中心 c と定数項を最小二乗で求める。
    solution, _, rank, _ = np.linalg.lstsq(
        np.c_[2 * base, np.ones(len(base))], (base ** 2).sum(axis=1), rcond=None)
    center = solution[:3]
    radii = np.linalg.norm(base - center, axis=1)
    if rank != 4 or radii.std() > 0.0001:
        raise ValueError("スティックの根元の形状を確認してください")
    return center.tolist()


right = bpy.data.collections["右手"].objects
material = right[name].material_slots[0].material
inputs = next(n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED").inputs
camera = next(o for o in right if o.type == "CAMERA")
to_view = camera.matrix_world.to_quaternion().inverted()
background = next(n for n in bpy.context.scene.world.node_tree.nodes if n.type == "BACKGROUND")
world = [v * background.inputs["Strength"].default_value
         for v in background.inputs["Color"].default_value[:3]]
lights = []
for obj in right:
    if obj.type == "LIGHT" and obj.data.type == "POINT":
        light = obj.data
        lights.append(dict(position=list(to_view @ obj.matrix_world.translation),
                           color=list(light.color), energy=light.energy,
                           radius=light.shadow_soft_size))

Path(out).write_text(json.dumps(dict(
    stickPivot=stick_pivot(stick_file),
    world=world, lights=lights,
    roughness=inputs["Roughness"].default_value,
    metallic=inputs["Metallic"].default_value,
    ior=inputs["IOR"].default_value,
    specular=inputs["Specular IOR Level"].default_value,
)), encoding="utf-8")
