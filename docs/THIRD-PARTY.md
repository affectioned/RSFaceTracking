# Third-party notices

RSFaceTracking is MIT or Apache-2.0. These parts are ported from other
projects, or follow their formats, under the licences below. No vendor
binaries are included: for HTC, PS VR2 Toolkit and Varjo, RSFaceTracking
loads the copies already installed on your PC.

| Part | From | Licence |
|---|---|---|
| Avatar parameters, formulas, binary encoding, native blob | [VRCFaceTracking](https://github.com/benaclejames/VRCFaceTracking) | Apache-2.0 ([text](VRCFaceTracking-LICENSE.txt)) |
| Virtual Desktop input (struct layout, conversions) | [guygodin/VirtualDesktop.VRCFaceTracking](https://github.com/guygodin/VirtualDesktop.VRCFaceTracking) | MIT, © 2023 guygodin |
| ALVR input | receiver mapping from [alvr-org/VRCFT-ALVR](https://github.com/alvr-org/VRCFT-ALVR); wire format from [alvr-org/ALVR](https://github.com/alvr-org/ALVR) | Apache-2.0; MIT |
| Steam Link input (addresses, mapping) | [ykeara/LinkFT](https://github.com/ykeara/LinkFT) | MIT, © 2023 ykeara |
| PICO input | [UnifiedPicoModule](https://github.com/WolalaQAQ/UnifiedPicoModule); the packet layout and shape order are PICO's own format | MIT, © 2026 UnifiedPicoModule contributors |
| Pimax / BrokenEye input (mapping) | [ghostiam/VRCFTTobiiAdvanced](https://github.com/ghostiam/VRCFTTobiiAdvanced); protocol from the [BrokenEye](https://github.com/ghostiam/BrokenEye) README (no code used) | MIT, © 2023 Vladislav Fursov |
| EyeTrackVR input (mapping) | [EyeTrackVR/ETVRTrackingModule](https://github.com/EyeTrackVR/ETVRTrackingModule); the EyeTrackVR app is used for its OSC addresses and shared-memory layout only | MIT, © 2023 Zdzislaw Goik |
| PS VR2 input | [PSVR2 Toolkit](https://github.com/BnuuySolutions/PSVR2Toolkit) (struct layouts, IPC) and its [VRCFT module](https://github.com/BnuuySolutions/PSVR2Toolkit.VRCFT) (conversion, ghostiam's LowPassFilter) | MIT. PSVR2 Toolkit's README says its eye data must not be used commercially. |
| Vive Streaming input, HTC lip mapping | HTC's [ViveStreamingFaceTrackingModule](https://github.com/ViveSoftware/ViveStreamingFaceTrackingModule) | HTC's licence, below |
| SRanipal input | behaviour matches VRCFaceTracking's SRanipal module (no licence: none of its code is used); lip and eye index orders from Khronos `openxr.h` | Apache-2.0 OR MIT (openxr.h) |
| Varjo input | struct layouts from Varjo's public Native SDK headers; behaviour matches VRCFaceTracking's Varjo module (no licence: none of its code used) | — |
| Phone / webcam inputs: ARKit mapping, iPhone Live Link, MeowFace | VRCFaceTracking's [ARKit compatibility table](https://github.com/VRCFaceTracking/docs) (docs, Apache-2.0) and [regzo2/VRCFaceTracking-MeowFace](https://github.com/regzo2/VRCFaceTracking-MeowFace) (JSON shape, eye and mouth maths ported) | Apache-2.0 ([text](VRCFaceTracking-LICENSE.txt)) |
| iFacialMocap input | text protocol and handshake from iFacialMocap's [developer page](https://www.ifacialmocap.com/for-developer/) and [Menithal/UnityIFM](https://github.com/Menithal/UnityIFM) (no code copied); eye and openness behaviour follows VRCFaceTracking's iFacialMocap module (no licence: behaviour only) | Apache-2.0, © 2021 Matti 'Menithal' Lahtinen (UnityIFM) |
| Live Link Face input | UDP packet layout (version 6) from Unreal Engine's Live Link listener as written down in [aelzeiny/Live-Link-Face-iPhone-App-Deserialization](https://github.com/aelzeiny/Live-Link-Face-iPhone-App-Deserialization) (no licence: format only, nothing copied); eye and openness behaviour follows [Dazbii/VRCFaceTracking-LiveLink](https://github.com/Dazbii/VRCFaceTracking-LiveLink) | Apache-2.0 (Dazbii module) |
| Webcam input (VMC) | the [VMC protocol specification](https://protocol.vmc.info/english) (message layout, ports; no code) | MIT |
| Babble / Bigscreen inputs | wire formats only; none of their code is used | — |
| OpenVR client library (`libopenvr_api.so`, Linux tarball only; Windows loads SteamVR's own copy) | [ValveSoftware/openvr](https://github.com/ValveSoftware/openvr), v2.5.1, shipped unmodified with its `LICENSE-OPENVR` | BSD-3-Clause, © Valve Corporation |

## HTC ViveStreamingFaceTrackingModule

© 2024 HTC Corporation. All Rights Reserved.

HTC grants you the rights to use, distribute and modify (if provided
in a source code form) the Work within the scope of the legitimate
development of software. The usage of the Work, with or without
modification, is permitted provided that the following conditions
are met:
* The Work is distributed in a source code form must retain the above
copyright notice, this list of conditions and the following
disclaimer.
* The Work is distributed in binary form must reproduce the above
copyright notice, this list of conditions and the following
disclaimer in the documentation and/or other materials provided
with the distributions.
* Neither HTC nor the names of its contributors may be used to
endorse or promote products derived from this software without
specific prior written permission.

THE WORK IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR CONTRIBUTORS BE
LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION
WITH THE WORK OR THE USE OR OTHER DEALINGS IN THE WORK. IN NO EVENT
SHALL HTC OR ITS SUPPLIERS BE LIABLE FOR ANY SPECIAL, INCIDENTAL,
INDIRECT, OR CONSEQUENTIAL DAMAGES WHATSOEVER (INCLUDING, WITHOUT
LIMITATION, DAMAGES FOR LOSS OF BUSINESS PROFITS, BUSINESS
INTERRUPTION, LOSS OF BUSINESS INFORMATION, OR ANY OTHER PECUNIARY
LOSS) ARISING OUT OF THE USE OF INABILITY TO USE THE WORK, EVEN IF HTC
HAS BEEN ADVISED OF THE POSSIBILITY OF SUCH DAMAGES.
