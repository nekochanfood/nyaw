# Acknowledgements

The images in `left/` and `right/` depict third-party VR controllers. They were rendered using 3D models and textures from the render model resources distributed with SteamVR. The button positions in the JSON files under `buttons/` are derived from the same resources.

## Trademarks

- Valve: Valve, Steam, SteamVR, Valve Index, Steam Frame, and the Steam logo are trademarks and/or registered trademarks of Valve Corporation in the United States and/or other countries.
- Meta: Meta, Meta Quest, Oculus, Oculus Rift, and Oculus Touch are trademarks of Meta Platforms, Inc. or its affiliates.
- HTC: HTC, VIVE, VIVE Focus, and the VIVE logo are trademarks or registered trademarks of HTC Corporation.
- PICO: PICO, PICO 4, and PICO 4 Ultra are trademarks or registered trademarks of PICO Technology Co., Ltd. or its affiliates.

All other trademarks, product names, and logos are the property of their respective owners. They are used only to identify the hardware shown.

## No affiliation

This project is not affiliated with, sponsored by, or endorsed by Valve Corporation, Meta Platforms, Inc., HTC Corporation, PICO Technology Co., Ltd., or any of their affiliates.

## Third-party assets and licensing

The controller designs, 3D models, textures, and logos remain the property of their respective rights holders. The GPL-3.0-or-later, MIT and Apache-2.0 licenses of this repository do not apply to those third-party materials, including where they appear in the rendered images. `source/ControllerRender.blend` contains neither the model geometry nor the textures. It links to `source/models.blend`, which `tools/build_models.py` generates from a local SteamVR installation and which is not part of the repository, and the textures are read from that installation. This acknowledgement does not grant any right to use or redistribute them.
