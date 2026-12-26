"""SteamVR のレンダーモデルから、ControllerRender.blend がリンクする source/models.blend を作る。

  blender -b --factory-startup --python-exit-code 1 -P tools/build_models.py

models.blend は SteamVR のデータを含むのでコミットしない。SteamVR の場所は環境変数 STEAMVR_DIR で変えられる。
モデルを追加するなら MODELS に名前を足して作り直し、.blend ではその名前のメッシュをリンクする。
"""
import sys
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
import button_map

OUT = Path(__file__).resolve().parent.parent / "source" / "models.blend"

# .blend がリンクするメッシュの名前 (末尾の .001 は、同じモデルを左右で別のメッシュにしたもの)
MODELS = [
    f"{name}_{hand}"
    for name in ("frame_controller", "oculus_cv1_controller", "oculus_quest2_controller",
                 "oculus_quest_plus_controller", "oculus_quest_pro_controller", "oculus_rifts_controller",
                 "pico_4_controller", "pico_4_ultra_controller", "valve_controller_knu_1_0",
                 "vive_focus3_controller")
    for hand in ("left", "right")
] + ["vr_controller_vive_1_5", "vr_controller_vive_1_5.001"]
# SteamVR の OBJ の法線では陰影が崩れるので、形状から計算し直す
RECOMPUTE_NORMALS = {"oculus_rifts_controller_left", "pico_4_controller_left",
                     "vive_focus3_controller_right", "valve_controller_knu_1_0_right"}
# 全体の OBJ に含まれない部品。結合して、2つ目の材質スロットを割り当てる
EXTRA_PARTS = {"oculus_quest_pro_controller_left": "button_x", "oculus_quest_pro_controller_right": "button_a"}


def load(path):
    bpy.ops.wm.obj_import(filepath=str(path), use_split_objects=False, use_split_groups=False)
    (obj,) = bpy.context.selected_objects
    return obj


def build(name):
    base = name.split(".")[0]
    source = button_map.SOURCE_MODEL.get(base, base)
    folder = button_map.model_dir(source)
    obj = load(folder / f"{source}.obj")
    slots = 1
    if name in EXTRA_PARTS:
        part = load(folder / f"{source}_{EXTRA_PARTS[name]}.obj")
        # 結合で材質の枠が分かれるように、別々の仮の材質を付ける
        for target, label in ((obj, "a"), (part, "b")):
            target.data.materials.clear()
            target.data.materials.append(bpy.data.materials.new(label))
        bpy.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        part.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.join()
        slots = 2
    mesh = obj.data
    mesh.name = name
    assert mesh.name == name, f"メッシュの名前が重複している: {mesh.name}"
    if name in RECOMPUTE_NORMALS:
        mesh.attributes.remove(mesh.attributes["custom_normal"])
    # 材質は .blend の側で割り当てるので、枠だけを残す
    indices = [0] * len(mesh.polygons)
    mesh.polygons.foreach_get("material_index", indices)
    mesh.materials.clear()
    for _ in range(slots):
        mesh.materials.append(None)
    mesh.polygons.foreach_set("material_index", indices)
    mesh.update()
    bpy.data.objects.remove(obj)
    return mesh


bpy.ops.wm.read_factory_settings(use_empty=True)
meshes = {build(name) for name in MODELS}
bpy.data.libraries.write(str(OUT), meshes, fake_user=True, compress=True)
print(f"DONE {len(meshes)} meshes -> {OUT}")
