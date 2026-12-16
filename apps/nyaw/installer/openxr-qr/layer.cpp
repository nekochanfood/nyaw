// Linux 専用の明示 API Layer。主アプリの Vulkan セッション 1 つを扱う。
#define XR_USE_GRAPHICS_API_VULKAN
#include <vulkan/vulkan.h>
#include <openxr/openxr.h>
#include <openxr/openxr_platform.h>
#include <openxr/openxr_loader_negotiation.h>
#include <algorithm>
#include <array>
#include <cerrno>
#include <chrono>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <optional>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

namespace {
using namespace std::chrono_literals;
using Clock = std::chrono::steady_clock;
struct Fd {
    int fd = -1;
    void reset(int value = -1) {
        if (fd >= 0)
            close(fd);
        fd = value;
    }
    ~Fd() { reset(); }
};

struct Chain {
    XrSwapchain handle;
    uint32_t width, height, layers;
    bool bgra;
    // 複数の画像を先に取得しても、解放するのは取得順。
    std::array<XrSwapchainImageVulkanKHR, 32> images;
    uint32_t count;
    uint32_t indices[32], first, pending;
};
struct Region {
    uint32_t w, h, x, y, width, height;
};
static_assert(sizeof(Region) == 24);

bool crop(const XrRect2Di &rect, const float *request, Region &r) {
    for (int i = 0; i < 4; i++)
        if (!(request[i] >= 0 && request[i] <= 1))
            return false;
    if (request[0] >= request[2] || request[1] >= request[3])
        return false;
    r.w = rect.extent.width;
    r.h = rect.extent.height;
    r.x = std::floor(double(request[0]) * r.w);
    r.y = std::floor(double(request[1]) * r.h);
    r.width = std::ceil(double(request[2]) * r.w) - r.x;
    r.height = std::ceil(double(request[3]) * r.h) - r.y;
    return r.width && r.height && r.width <= 4096 && r.height <= 4096;
}

struct Readback {
    VkDevice device;
    VkCommandPool pool{};
    VkBuffer buffer{};
    VkDeviceMemory memory{};
    VkFence fence{};
    bool pending{};

    bool wait() {
        auto result = vkWaitForFences(device, 1, &fence, VK_TRUE, UINT64_MAX);
        // デバイス消失は、保留中の処理に関する Vulkan の資源破棄条件も満たす。
        pending = result != VK_SUCCESS && result != VK_ERROR_DEVICE_LOST;
        return result == VK_SUCCESS;
    }

    ~Readback() {
        // 撮影が失敗しても、コピー元を xrReleaseSwapchainImage に返す前に処理の終了を待つ。
        while (pending) {
            usleep(1000);
            wait();
        }
        if (fence)
            vkDestroyFence(device, fence, nullptr);
        if (pool)
            vkDestroyCommandPool(device, pool, nullptr);
        if (buffer)
            vkDestroyBuffer(device, buffer, nullptr);
        if (memory)
            vkFreeMemory(device, memory, nullptr);
    }

    bool allocate(VkPhysicalDevice physical, VkDeviceSize size) {
        VkBufferCreateInfo bi{VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO};
        bi.size = size;
        bi.usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT;
        if (vkCreateBuffer(device, &bi, nullptr, &buffer) != VK_SUCCESS)
            return false;
        VkMemoryRequirements mr;
        vkGetBufferMemoryRequirements(device, buffer, &mr);
        VkPhysicalDeviceMemoryProperties props;
        vkGetPhysicalDeviceMemoryProperties(physical, &props);
        constexpr auto flags = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
        uint32_t i = 0;
        while (i < props.memoryTypeCount &&
               (!(mr.memoryTypeBits & (1u << i)) || (props.memoryTypes[i].propertyFlags & flags) != flags))
            ++i;
        if (i == props.memoryTypeCount)
            return false;
        VkMemoryAllocateInfo ai{VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, nullptr, mr.size, i};
        if (vkAllocateMemory(device, &ai, nullptr, &memory) != VK_SUCCESS ||
            vkBindBufferMemory(device, buffer, memory, 0) != VK_SUCCESS)
            return false;
        return true;
    }

    bool copy(const XrGraphicsBindingVulkanKHR &gpu, VkImage image, const XrSwapchainSubImage &view,
              const Region &r, bool bgra, int fd) {
        const VkDeviceSize size = VkDeviceSize(r.width) * r.height * 4;
        if (!allocate(gpu.physicalDevice, size))
            return false;
        VkCommandPoolCreateInfo pi{VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, nullptr, 0,
                                   gpu.queueFamilyIndex};
        if (vkCreateCommandPool(device, &pi, nullptr, &pool) != VK_SUCCESS)
            return false;
        VkCommandBuffer cb;
        VkCommandBufferAllocateInfo ca{VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, nullptr, pool,
                                       VK_COMMAND_BUFFER_LEVEL_PRIMARY, 1};
        VkCommandBufferBeginInfo begin{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
        if (vkAllocateCommandBuffers(device, &ca, &cb) != VK_SUCCESS ||
            vkBeginCommandBuffer(cb, &begin) != VK_SUCCESS)
            return false;
        // 解放直前の色画像は COLOR_ATTACHMENT_OPTIMAL。左目の層だけを遷移させ、元に戻す。
        VkImageMemoryBarrier bar{VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER};
        bar.srcQueueFamilyIndex = bar.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
        bar.image = image;
        bar.subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, view.imageArrayIndex, 1};
        bar.srcAccessMask = VK_ACCESS_MEMORY_WRITE_BIT;
        bar.dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
        bar.oldLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
        bar.newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
        vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0,
                             nullptr, 0, nullptr, 1, &bar);
        VkBufferImageCopy area{};
        area.imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, 0, view.imageArrayIndex, 1};
        area.imageOffset = {view.imageRect.offset.x + int(r.x), view.imageRect.offset.y + int(r.y), 0};
        area.imageExtent = {r.width, r.height, 1};
        vkCmdCopyImageToBuffer(cb, image, bar.newLayout, buffer, 1, &area);
        std::swap(bar.oldLayout, bar.newLayout);
        bar.srcAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
        bar.dstAccessMask = VK_ACCESS_MEMORY_READ_BIT;
        VkMemoryBarrier host{VK_STRUCTURE_TYPE_MEMORY_BARRIER, nullptr, VK_ACCESS_TRANSFER_WRITE_BIT,
                             VK_ACCESS_HOST_READ_BIT};
        vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT,
                             VK_PIPELINE_STAGE_ALL_COMMANDS_BIT | VK_PIPELINE_STAGE_HOST_BIT, 0, 1, &host, 0,
                             nullptr, 1, &bar);
        if (vkEndCommandBuffer(cb) != VK_SUCCESS)
            return false;
        VkQueue queue;
        vkGetDeviceQueue(device, gpu.queueFamilyIndex, gpu.queueIndex, &queue);
        VkSubmitInfo submit{VK_STRUCTURE_TYPE_SUBMIT_INFO};
        submit.commandBufferCount = 1;
        submit.pCommandBuffers = &cb;
        VkFenceCreateInfo fi{VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
        if (vkCreateFence(device, &fi, nullptr, &fence) != VK_SUCCESS)
            return false;
        if (vkQueueSubmit(queue, 1, &submit, fence) != VK_SUCCESS)
            return false;
        pending = true;
        if (!wait())
            return false;
        void *pixels;
        if (vkMapMemory(device, memory, 0, size, 0, &pixels) != VK_SUCCESS)
            return false;
        auto *bytes = static_cast<unsigned char *>(pixels);
        if (bgra)
            for (size_t j = 0; j < size; j += 4)
                std::swap(bytes[j], bytes[j + 2]);
        bool ok =
            pwrite(fd, &r, sizeof r, 0) == sizeof r && pwrite(fd, pixels, size, sizeof r) == ssize_t(size);
        vkUnmapMemory(device, memory);
        return ok;
    }
};

struct Capture {
    Fd peer, image;
    std::optional<Region> request;
    Clock::time_point retry{};
    XrSwapchainSubImage left{};
    XrGraphicsBindingVulkanKHR gpu{};
    XrSession session{};
    std::array<Chain, 16> chains{};

    Chain *find(XrSwapchain handle) {
        for (auto &c : chains)
            if (c.handle == handle)
                return &c;
        return nullptr;
    }
    void disconnect() {
        peer.reset();
        image.reset();
        request.reset();
        left = {};
    }
    void connect_if_needed() {
        if (peer.fd >= 0 || Clock::now() < retry)
            return;
        retry = Clock::now() + 500ms;
        sockaddr_un addr{};
        const char *path = std::getenv("OPENXR_QR_SOCKET");
        if (!path || path[0] != '/')
            return;
        const size_t n = strlen(path);
        if (n >= sizeof addr.sun_path)
            return;
        addr.sun_family = AF_UNIX;
        memcpy(addr.sun_path, path, n + 1);
        peer.reset(socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0));
        ucred cred{};
        socklen_t len = sizeof cred;
        if (peer.fd < 0 ||
            connect(peer.fd, reinterpret_cast<sockaddr *>(&addr), offsetof(sockaddr_un, sun_path) + 1 + n) <
                0 ||
            getsockopt(peer.fd, SOL_SOCKET, SO_PEERCRED, &cred, &len) < 0 || cred.uid != geteuid())
            peer.reset();
    }

    void before_release(Chain &c) {
        if (peer.fd < 0 || left.swapchain != c.handle)
            return;
        if (!request) {
            float bounds[4];
            auto n = recv(peer.fd, bounds, sizeof bounds, MSG_DONTWAIT);
            if (n < 0 && (errno == EAGAIN || errno == EINTR))
                return;
            Region r{};
            if (n != sizeof bounds || !crop(left.imageRect, bounds, r)) {
                disconnect();
                return;
            }
            request = r;
        }
        // 同じフレームで対象が再度解放されたら、最後の画像だけを返す。
        image.reset(memfd_create("nyaw-qr", MFD_CLOEXEC));
        Readback readback{gpu.device};
        if (image.fd < 0 ||
            !readback.copy(gpu, c.images[c.indices[c.first]].image, left, *request, c.bgra, image.fd))
            disconnect();
    }

    void send_image() {
        char marker = 1;
        iovec io{&marker, 1};
        alignas(cmsghdr) char control[CMSG_SPACE(sizeof(int))]{};
        msghdr msg{};
        msg.msg_iov = &io;
        msg.msg_iovlen = 1;
        msg.msg_control = control;
        msg.msg_controllen = sizeof control;
        auto *c = CMSG_FIRSTHDR(&msg);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(c), &image.fd, sizeof image.fd);
        sendmsg(peer.fd, &msg, MSG_NOSIGNAL | MSG_DONTWAIT);
    }

    const XrSwapchainSubImage *left_view(const XrFrameEndInfo &frame) {
        const XrSwapchainSubImage *view = nullptr;
        for (uint32_t i = 0; i < frame.layerCount; i++) {
            auto *layer = frame.layers[i];
            if (layer->type != XR_TYPE_COMPOSITION_LAYER_PROJECTION)
                continue;
            auto *projection = reinterpret_cast<const XrCompositionLayerProjection *>(layer);
            if (projection->viewCount == 2)
                view = &projection->views[0].subImage;
            break;
        }
        auto *chain = view ? find(view->swapchain) : nullptr;
        if (!chain || view->imageArrayIndex >= chain->layers)
            return nullptr;
        const auto &rect = view->imageRect;
        if (rect.offset.x < 0 || rect.offset.y < 0 || rect.extent.width <= 0 || rect.extent.height <= 0 ||
            uint64_t(rect.offset.x) + rect.extent.width > chain->width ||
            uint64_t(rect.offset.y) + rect.extent.height > chain->height)
            return nullptr;
        return view;
    }

    void submitted(const XrFrameEndInfo &frame) {
        const auto *view = left_view(frame);
        if (!view) {
            disconnect();
            return;
        }
        const auto &rect = view->imageRect;
        // 解放時点では直前の提出しか分からない。今回も同じ左目であることを確かめる。
        if (image.fd >= 0) {
            if (left.swapchain == view->swapchain && left.imageArrayIndex == view->imageArrayIndex &&
                !memcmp(&left.imageRect, &rect, sizeof rect))
                send_image();
            disconnect();
            retry = {};
        }
        left = *view;
        connect_if_needed();
    }
};

Capture capture;
std::mutex lock;
PFN_xrGetInstanceProcAddr next_proc;
PFN_xrCreateSession create_session;
PFN_xrDestroySession destroy_session;
PFN_xrCreateSwapchain create_chain;
PFN_xrDestroySwapchain destroy_chain;
PFN_xrEnumerateSwapchainImages enumerate;
PFN_xrAcquireSwapchainImage acquire;
PFN_xrReleaseSwapchainImage release;
PFN_xrEndFrame end_frame;
PFN_xrDestroyInstance destroy_instance;

XrResult on_session(XrInstance instance, const XrSessionCreateInfo *info, XrSession *out) {
    auto result = create_session(instance, info, out);
    if (XR_SUCCEEDED(result)) {
        std::lock_guard guard(lock);
        if (!capture.session)
            for (auto *p = static_cast<const XrBaseInStructure *>(info->next); p; p = p->next) {
                if (p->type == XR_TYPE_GRAPHICS_BINDING_VULKAN_KHR) {
                    capture.gpu = *reinterpret_cast<const XrGraphicsBindingVulkanKHR *>(p);
                    capture.session = *out;
                    break;
                }
            }
    }
    return result;
}
void clear_session() {
    capture.disconnect();
    capture.session = {};
    capture.chains = {};
}
XrResult on_destroy_session(XrSession session) {
    std::lock_guard guard(lock);
    if (session == capture.session)
        clear_session();
    return destroy_session(session);
}
XrResult on_destroy_instance(XrInstance instance) {
    std::lock_guard guard(lock);
    clear_session();
    return destroy_instance(instance);
}
bool supported(const XrSwapchainCreateInfo &info) {
    if (info.sampleCount != 1 || info.faceCount != 1 || info.createFlags ||
        !(info.usageFlags & XR_SWAPCHAIN_USAGE_COLOR_ATTACHMENT_BIT))
        return false;
    return info.format == VK_FORMAT_R8G8B8A8_UNORM || info.format == VK_FORMAT_R8G8B8A8_SRGB ||
           info.format == VK_FORMAT_B8G8R8A8_UNORM || info.format == VK_FORMAT_B8G8R8A8_SRGB;
}

XrResult on_create(XrSession session, const XrSwapchainCreateInfo *info, XrSwapchain *out) {
    std::lock_guard guard(lock);
    auto *c = capture.find(XR_NULL_HANDLE);
    if (!c || session != capture.session || !supported(*info))
        return create_chain(session, info, out);
    auto copy = *info;
    copy.usageFlags |= XR_SWAPCHAIN_USAGE_TRANSFER_SRC_BIT;
    auto result = create_chain(session, &copy, out);
    if (XR_FAILED(result))
        return copy.usageFlags == info->usageFlags ? result : create_chain(session, info, out);
    *c = {};
    for (auto &img : c->images)
        img.type = XR_TYPE_SWAPCHAIN_IMAGE_VULKAN_KHR;
    if (XR_SUCCEEDED(enumerate(*out, c->images.size(), &c->count,
                               reinterpret_cast<XrSwapchainImageBaseHeader *>(c->images.data()))) &&
        c->count && c->count <= c->images.size()) {
        c->handle = *out;
        c->width = info->width;
        c->height = info->height;
        c->layers = info->arraySize;
        c->bgra = info->format == VK_FORMAT_B8G8R8A8_UNORM || info->format == VK_FORMAT_B8G8R8A8_SRGB;
    }
    return result;
}
XrResult on_destroy(XrSwapchain sc) {
    std::lock_guard guard(lock);
    if (capture.left.swapchain == sc)
        capture.disconnect();
    if (auto *c = capture.find(sc))
        *c = {};
    return destroy_chain(sc);
}
XrResult on_acquire(XrSwapchain sc, const XrSwapchainImageAcquireInfo *info, uint32_t *index) {
    auto result = acquire(sc, info, index);
    std::lock_guard guard(lock);
    if (auto *c = capture.find(sc); c && XR_SUCCEEDED(result)) {
        if (*index >= c->count || c->pending >= c->count) {
            capture.disconnect();
            *c = {};
        } else
            c->indices[(c->first + c->pending++) % c->count] = *index;
    }
    return result;
}
XrResult on_release(XrSwapchain sc, const XrSwapchainImageReleaseInfo *info) {
    std::lock_guard guard(lock);
    auto *c = capture.find(sc);
    if (c && c->pending)
        capture.before_release(*c);
    auto result = release(sc, info);
    if (c && c->pending) {
        if (XR_SUCCEEDED(result)) {
            c->first = (c->first + 1) % c->count;
            --c->pending;
        } else
            capture.disconnect();
    }
    return result;
}
XrResult on_frame(XrSession session, const XrFrameEndInfo *frame) {
    auto result = end_frame(session, frame);
    std::lock_guard guard(lock);
    if (session == capture.session) {
        if (XR_SUCCEEDED(result))
            capture.submitted(*frame);
        else
            capture.disconnect();
    }
    return result;
}

XrResult get_proc(XrInstance instance, const char *name, PFN_xrVoidFunction *out) {
    auto result = next_proc(instance, name, out);
    if (XR_FAILED(result))
        return result;
#define INTERCEPT(api, fn)                                                                                   \
    if (!strcmp(name, #api))                                                                                 \
    *out = reinterpret_cast<PFN_xrVoidFunction>(fn)
    INTERCEPT(xrCreateSession, on_session);
    INTERCEPT(xrDestroySession, on_destroy_session);
    INTERCEPT(xrDestroyInstance, on_destroy_instance);
    INTERCEPT(xrCreateSwapchain, on_create);
    INTERCEPT(xrDestroySwapchain, on_destroy);
    INTERCEPT(xrAcquireSwapchainImage, on_acquire);
    INTERCEPT(xrReleaseSwapchainImage, on_release);
    INTERCEPT(xrEndFrame, on_frame);
#undef INTERCEPT
    return result;
}
XrResult init(const XrInstanceCreateInfo *info, const XrApiLayerCreateInfo *layer, XrInstance *instance) {
    auto copy = *layer;
    copy.nextInfo = layer->nextInfo->next;
    next_proc = layer->nextInfo->nextGetInstanceProcAddr;
    auto result = layer->nextInfo->nextCreateApiLayerInstance(info, &copy, instance);
    if (XR_FAILED(result))
        return result;
#define LOAD(api, fn) next_proc(*instance, #api, reinterpret_cast<PFN_xrVoidFunction *>(&fn))
    LOAD(xrCreateSession, create_session);
    LOAD(xrDestroySession, destroy_session);
    LOAD(xrDestroyInstance, destroy_instance);
    LOAD(xrCreateSwapchain, create_chain);
    LOAD(xrDestroySwapchain, destroy_chain);
    LOAD(xrEnumerateSwapchainImages, enumerate);
    LOAD(xrAcquireSwapchainImage, acquire);
    LOAD(xrReleaseSwapchainImage, release);
    LOAD(xrEndFrame, end_frame);
#undef LOAD
    return result;
}
} // namespace

extern "C" __attribute__((visibility("default"))) XrResult xrNegotiateLoaderApiLayerInterface(
    const XrNegotiateLoaderInfo *loader, const char *, XrNegotiateApiLayerRequest *request) {
    if (!loader || !request || loader->minInterfaceVersion > 1 || loader->maxInterfaceVersion < 1 ||
        loader->maxApiVersion < XR_MAKE_VERSION(1, 0, 0))
        return XR_ERROR_INITIALIZATION_FAILED;
    request->layerInterfaceVersion = 1;
    request->layerApiVersion = std::min<XrVersion>(loader->maxApiVersion, XR_CURRENT_API_VERSION);
    request->getInstanceProcAddr = get_proc;
    request->createApiLayerInstance = init;
    return XR_SUCCESS;
}
