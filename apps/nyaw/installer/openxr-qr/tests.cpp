// GPU なしで切り抜き、非対応の画像、左右の選択と解放順を検査する。
#include "layer.cpp"
#include <cassert>

static void test_crop() {
    XrRect2Di rect{{50, 10}, {101, 91}};
    float request[]{0.25f, 0.25f, 0.75f, 0.75f};
    Region r{};
    assert(crop(rect, request, r));
    assert(r.x == 25 && r.y == 22 && r.width == 51 && r.height == 47);
    request[0] = NAN;
    assert(!crop(rect, request, r));
    request[0] = 0.75f;
    assert(!crop(rect, request, r));
    request[0] = 0;
    rect.extent.width = 8192;
    assert(!crop(rect, request, r));
}

static int attempts;
static XrResult fake_create(XrSession, const XrSwapchainCreateInfo *info, XrSwapchain *) {
    ++attempts;
    if (info->usageFlags & XR_SWAPCHAIN_USAGE_TRANSFER_SRC_BIT)
        return XR_ERROR_FEATURE_UNSUPPORTED;
    return XR_SUCCESS;
}

static void test_passthrough() {
    create_chain = fake_create;
    capture.session = reinterpret_cast<XrSession>(1);
    XrSwapchainCreateInfo info{XR_TYPE_SWAPCHAIN_CREATE_INFO};
    info.sampleCount = info.faceCount = 1;
    info.format = VK_FORMAT_R8G8B8A8_UNORM;
    info.usageFlags = XR_SWAPCHAIN_USAGE_COLOR_ATTACHMENT_BIT;
    XrSwapchain out{};
    assert(on_create(capture.session, &info, &out) == XR_SUCCESS && attempts == 2);
    info.createFlags = XR_SWAPCHAIN_CREATE_PROTECTED_CONTENT_BIT;
    assert(on_create(capture.session, &info, &out) == XR_SUCCESS && attempts == 3);
    info.createFlags = 0;
    info.sampleCount = 4;
    assert(on_create(capture.session, &info, &out) == XR_SUCCESS && attempts == 4);
}

static void test_stereo() {
    auto &c = capture.chains[0];
    c.handle = reinterpret_cast<XrSwapchain>(1);
    c.count = c.layers = 2;
    c.width = c.height = 100;
    capture.retry = Clock::time_point::max();
    XrCompositionLayerProjectionView views[2]{};
    views[0].subImage = {c.handle, {{20, 10}, {80, 90}}, 1};
    views[1].subImage = {c.handle, {{0, 0}, {100, 100}}, 0};
    XrCompositionLayerProjection layer{XR_TYPE_COMPOSITION_LAYER_PROJECTION};
    layer.viewCount = 2;
    layer.views = views;
    auto *base = reinterpret_cast<const XrCompositionLayerBaseHeader *>(&layer);
    XrFrameEndInfo frame{XR_TYPE_FRAME_END_INFO};
    frame.layerCount = 1;
    frame.layers = &base;
    capture.submitted(frame);
    assert(capture.left.imageArrayIndex == 1 && capture.left.imageRect.offset.x == 20);
    acquire = [](XrSwapchain, const XrSwapchainImageAcquireInfo *, uint32_t *) { return XR_SUCCESS; };
    release = [](XrSwapchain, const XrSwapchainImageReleaseInfo *) { return XR_SUCCESS; };
    uint32_t first = 1, second = 0;
    on_acquire(c.handle, nullptr, &first);
    on_acquire(c.handle, nullptr, &second);
    assert(c.pending == 2 && c.indices[c.first] == first);
    on_release(c.handle, nullptr);
    assert(c.pending == 1 && c.indices[c.first] == second);
    views[0].subImage.imageRect.offset.x = 21;
    capture.submitted(frame);
    assert(!capture.left.swapchain);
}

int main() {
    test_crop();
    test_passthrough();
    test_stereo();
}
