use crate::{
    AnyElement, AnyEntity, AnyWeakEntity, App, AvailableSpace, Bounds, ContentMask, Context,
    Element, ElementId, Entity, EntityId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, PaintIndex, Pixels, PrepaintStateIndex, Render, RenderOnce, Size, Style,
    StyleRefinement, TextStyle, WeakEntity,
};
use crate::{Empty, Window};
use crate::{Hitbox, Point, ScaledPixels, px, scene::Recording};
use anyhow::Result;
use gpui_util::collections::FxHashSet;
use refineable::Refineable;
use std::mem;
use std::{
    any::{TypeId, type_name},
    fmt,
    ops::Range,
};

/// A dynamically-typed view handle that can be downcast to a specific `Entity<V>`.
///
/// This is the type-erased counterpart to [`ViewElement`]: it holds an entity plus
/// a function pointer to its render, and is itself a [`View`], so embedding it as an
/// element goes through the same [`ViewElement`] machinery as any other view.
#[derive(Clone, Debug)]
pub struct AnyView {
    entity: AnyEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
    view_type_name: &'static str,
}

impl<V: Render> From<Entity<V>> for AnyView {
    fn from(value: Entity<V>) -> Self {
        AnyView {
            entity: value.into_any(),
            render: any_view::render::<V>,
            view_type_name: type_name::<V>(),
        }
    }
}

impl AnyView {
    /// Embed this view as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is recycled from the previous frame unless
    /// [Context::notify] was called on the backing entity since it was rendered
    /// (or [Window::refresh] is called, which ignores caching).
    pub fn cached(self, style: StyleRefinement) -> ViewElement<AnyView> {
        self.into_element().cached(style)
    }

    /// Convert this to a weak handle.
    pub fn downgrade(&self) -> AnyWeakView {
        AnyWeakView {
            entity: self.entity.downgrade(),
            render: self.render,
            view_type_name: self.view_type_name,
        }
    }

    /// Convert this to a [Entity] of a specific type.
    /// If this handle does not contain a view of the specified type, returns itself in an `Err` variant.
    pub fn downcast<T: 'static>(self) -> Result<Entity<T>, Self> {
        match self.entity.downcast() {
            Ok(entity) => Ok(entity),
            Err(entity) => Err(Self {
                entity,
                render: self.render,
                view_type_name: self.view_type_name,
            }),
        }
    }

    /// Gets the [TypeId] of the underlying view.
    pub fn entity_type(&self) -> TypeId {
        self.entity.entity_type
    }

    /// The [`EntityId`] of this view.
    pub fn entity_id(&self) -> EntityId {
        self.entity.entity_id()
    }
}

impl PartialEq for AnyView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl Eq for AnyView {}

/// `AnyView` is the type-erased [`View`]: its `render` is a function pointer rather
/// than a concrete type, but it participates in the reactive graph exactly like any
/// other view via [`ViewElement`].
impl View for AnyView {
    fn entity_id(&self) -> Option<EntityId> {
        Some(self.entity.entity_id())
    }

    #[cfg(not(gpui_hot_reload))]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.render)(&self, window, cx)
    }

    // The stored function pointer was captured from the original binary, so it must be looked up
    // in the jump table to reach the patched render.
    #[cfg(gpui_hot_reload)]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        subsecond::HotFn::current(self.render).call((&self, window, cx))
    }
}

impl<V: 'static + Render> IntoElement for Entity<V> {
    type Element = ViewElement<Entity<V>>;

    fn into_element(self) -> Self::Element {
        ViewElement::with_type_name(self, type_name::<V>())
    }

    #[inline(never)]
    fn into_any_element(self) -> AnyElement {
        self.into_element().into_any()
    }
}

impl IntoElement for AnyView {
    type Element = ViewElement<AnyView>;

    fn into_element(self) -> Self::Element {
        let view_type_name = self.view_type_name;
        ViewElement::with_type_name(self, view_type_name)
    }
}

/// A weak, dynamically-typed view handle.
pub struct AnyWeakView {
    entity: AnyWeakEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
    view_type_name: &'static str,
}

impl AnyWeakView {
    /// Upgrade to a strong `AnyView` handle, if the view is still alive.
    pub fn upgrade(&self) -> Option<AnyView> {
        let entity = self.entity.upgrade()?;
        Some(AnyView {
            entity,
            render: self.render,
            view_type_name: self.view_type_name,
        })
    }
}

impl<V: 'static + Render> From<WeakEntity<V>> for AnyWeakView {
    fn from(view: WeakEntity<V>) -> Self {
        AnyWeakView {
            entity: view.into(),
            render: any_view::render::<V>,
            view_type_name: type_name::<V>(),
        }
    }
}

impl PartialEq for AnyWeakView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl std::fmt::Debug for AnyWeakView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnyWeakView")
            .field("entity_id", &self.entity.entity_id)
            .finish_non_exhaustive()
    }
}

mod any_view {
    use crate::{AnyElement, AnyView, App, IntoElement, Render, Window};

    pub(crate) fn render<V: 'static + Render>(
        view: &AnyView,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let view = view.clone().downcast::<V>().unwrap();
        // Record the view's Render type name so the accessibility debug dump can
        // attribute nodes to the view that produced them.
        #[cfg(debug_assertions)]
        window
            .a11y
            .view_type_names
            .insert(view.entity_id(), std::any::type_name::<V>());
        view.update(cx, |view, cx| view.render(window, cx).into_any_element())
    }
}

/// A renderable that participates in GPUI's reactive graph — the unifying model
/// behind [`Render`] and [`RenderOnce`].
///
/// When `entity_id()` returns `Some`, that id becomes the view's identity: it gets
/// a unique element-id space (so internal `use_state` / `.id(..)` never collide
/// across siblings) and `cx.notify()` on that entity re-renders only this view's
/// subtree. `None` behaves like a stateless component.
///
/// You rarely implement `View` directly. `Entity<T: Render>` and any `T: RenderOnce`
/// get a blanket impl below; implement it by hand only when a component needs both
/// parent-supplied props *and* a backing entity for identity.
pub trait View: 'static + Sized {
    /// This view's identity, if it has one. A view typically holds the backing
    /// entity as a field and returns its [`EntityId`] here.
    ///
    /// The id becomes this view's [`ElementId`], so two views keyed on the same
    /// entity must not be rendered at the same position in the element tree
    /// (e.g. as siblings under the same parent): their internal element state
    /// (`use_state`, scroll offsets, etc.) would silently collide. Nesting is
    /// fine — the id is scoped by the parent path.
    fn entity_id(&self) -> Option<EntityId>;

    /// Render this view into an element tree, consuming `self`.
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement;
}

/// A stateless component (`RenderOnce`) is a `View` with no identity.
impl<T: RenderOnce> View for T {
    fn entity_id(&self) -> Option<EntityId> {
        None
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        RenderOnce::render(self, window, cx)
    }
}

/// An entity that renders itself (`Render`) is a `View` keyed on its own id.
impl<T: Render> View for Entity<T> {
    fn entity_id(&self) -> Option<EntityId> {
        Some(Entity::entity_id(self))
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.update(cx, |this, cx| {
            Render::render(this, window, cx).into_any_element()
        })
    }
}

impl<T: Render> Entity<T> {
    /// Embed this entity as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is reused until the entity is notified (or the
    /// cached bounds / text style change). Caching requires a definite size:
    /// a cached view is laid out from `style` and is *not* measured from its
    /// contents. Use [`ViewElement::new`] (or `.child(entity)`) for the
    /// uncached case.
    #[track_caller]
    pub fn cached(self, style: StyleRefinement) -> ViewElement<Entity<T>> {
        ViewElement::with_type_name(self, type_name::<T>()).cached(style)
    }

    /// PANTHER: embed this entity so that, while it is `moving`, what it painted is reused at another place,
    /// under another clip, and with another opacity (a page sliding in and out). Works below a view that is
    /// rendered again. It is laid out from `style`, like [`Entity::cached`].
    ///
    /// It is rendered again when it (or an entity it read) was notified, when it asked for a redraw, when the
    /// views around it did more than show the next moment of the movement ([`Window::only_redrawn`]), when
    /// something else in it came under the pointer, before a press or a slide starts and while something holds
    /// the press (they are compared with bounds kept from the prepaint), and whenever it is not `moving`. What
    /// is reused moves by whole device pixels, so it is up to half a pixel off until then. What must be
    /// prepainted in every frame calls [`Window::pin_layer`].
    #[track_caller]
    pub fn layer(self, style: StyleRefinement, moving: bool) -> ViewElement<Entity<T>> {
        let mut element = self.cached(style);
        element.layer = Some(moving);
        element
    }
}

/// The element type for [`View`] implementations. Wraps a `View` and hooks it
/// into layout, prepaint, and paint. Constructed via [`ViewElement::new`].
#[doc(hidden)]
pub struct ViewElement<V: View> {
    view: Option<V>,
    entity_id: Option<EntityId>,
    cached_style: Option<StyleRefinement>,
    /// PANTHER: for [`Entity::layer`], whether it is moving.
    layer: Option<bool>,
    #[cfg(feature = "profiler")]
    view_type_name: &'static str,
    #[cfg(debug_assertions)]
    source: &'static core::panic::Location<'static>,
}

impl<V: View> ViewElement<V> {
    /// Wrap a [`View`] as an element.
    #[track_caller]
    pub fn new(view: V) -> Self {
        Self::with_type_name(view, type_name::<V>())
    }

    /// Wraps a view whose draw time profiling attributes to `view_type_name`,
    /// such as an entity's type rather than [`Entity`]'s.
    #[track_caller]
    #[cfg_attr(not(feature = "profiler"), expect(unused_variables))]
    pub(crate) fn with_type_name(view: V, view_type_name: &'static str) -> Self {
        let entity_id = view.entity_id();
        ViewElement {
            entity_id,
            cached_style: None,
            layer: None,
            #[cfg(feature = "profiler")]
            view_type_name,
            view: Some(view),
            #[cfg(debug_assertions)]
            source: core::panic::Location::caller(),
        }
    }

    /// Enable caching of this view's rendered subtree, laid out at `style`.
    /// The composer supplies the layout style because caching skips rendering
    /// the contents to measure them.
    ///
    /// Crate-private on purpose: caching is only sound for entity-backed views,
    /// where [`Context::notify`] is the contract that busts the cache. A stateless
    /// view has no such contract, so a frozen subtree could never be invalidated.
    /// Reach this through [`Entity::cached`] or [`AnyView::cached`], which are
    /// entity-backed by construction.
    pub(crate) fn cached(mut self, style: StyleRefinement) -> Self {
        self.cached_style = Some(style);
        self
    }
}

struct ViewElementState {
    prepaint_range: Range<PrepaintStateIndex>,
    paint_range: Range<PaintIndex>,
    cache_key: ViewElementCacheKey,
    /// The entities the view accessed while it was last drawn, in any phase,
    /// restored when its prepaint is reused so the window stays subscribed.
    accessed_entities: FxHashSet<EntityId>,
}

/// PANTHER: what [`Entity::layer`] keeps between frames.
struct LayerState {
    /// Where it was rendered. What is recorded below is relative to the window, for this place.
    origin: Point<Pixels>,
    size: Size<Pixels>,
    text_style: TextStyle,
    scale: f32,
    /// Whether what follows was recorded.
    moving: bool,
    /// Without the clip of what is around the layer.
    hitboxes: Vec<Hitbox>,
    /// Without the clip and the opacity of what is around the layer. `None` if it cannot be reused.
    painted: Option<Recording>,
    /// Something in it is painted after everything else (a popover), outside `painted`, or has to be prepainted
    /// in every frame ([`Window::pin_layer`]).
    pinned: bool,
    /// Which of `hitboxes` the pointer was in when it was rendered.
    pointed: Vec<usize>,
    accessed_entities: FxHashSet<EntityId>,
    /// Where it was drawn last, in which frame, and what it left in that frame.
    drawn_at: Point<Pixels>,
    frame: u64,
    prepaint_range: Range<PrepaintStateIndex>,
    paint_range: Range<PaintIndex>,
}

impl LayerState {
    /// How far `origin` is from where it was rendered, in whole device pixels.
    fn offset(&self, origin: Point<Pixels>) -> Point<ScaledPixels> {
        (origin - self.origin)
            .scale(self.scale)
            .map(|v| ScaledPixels(v.0.round()))
    }
}

struct ViewElementCacheKey {
    bounds: Bounds<Pixels>,
    content_mask: ContentMask<Pixels>,
    text_style: TextStyle,
    opacity: f32,
}

#[cfg(not(gpui_hot_reload))]
#[inline]
fn render_view<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
    view.render(window, cx).into_any_element()
}

/// Every view and component render passes through this hot-patchable boundary, so the
/// patched code for that render and everything it calls runs on the next frame.
#[cfg(gpui_hot_reload)]
fn render_view<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
    #[inline(never)]
    fn render_view_impl<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
        view.render(window, cx).into_any_element()
    }

    subsecond::HotFn::current(render_view_impl::<V>).call((view, window, cx))
}

impl<V: View> Element for ViewElement<V> {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        self.entity_id.map(ElementId::View)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        #[cfg(debug_assertions)]
        return Some(self.source);

        #[cfg(not(debug_assertions))]
        return None;
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path: create a reactive boundary.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            let view = &mut self.view;
            let layout = request_layout_view(
                entity_id,
                self.cached_style.as_ref(),
                window,
                cx,
                &mut |window, cx| render_view(view.take().unwrap(), window, cx),
            );
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::RequestLayout,
            );
            layout
        } else {
            // Stateless path: isolate subtree via type name (no entity identity).
            request_layout_component(type_name::<V>(), window, cx, &mut |window, cx| {
                render_view(self.view.take().unwrap(), window, cx)
            })
        }
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            let view = &mut self.view;
            let render = &mut |window: &mut Window, cx: &mut App| {
                render_view(view.take().unwrap(), window, cx)
            };
            let prepainted = match self.layer {
                Some(moving) if element.is_none() => prepaint_layer(
                    entity_id,
                    global_id.unwrap(),
                    bounds,
                    moving,
                    window,
                    cx,
                    render,
                ),
                _ => prepaint_view(entity_id, global_id, bounds, element, window, cx, render),
            };
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::Prepaint,
            );
            prepainted
        } else {
            // Stateless path: just prepaint the element.
            prepaint_component(type_name::<V>(), element, window, cx)
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        element: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            if self.layer.is_some() && !window.is_inspector_picking(cx) {
                paint_layer(entity_id, global_id.unwrap(), bounds, element, window, cx);
            } else {
                paint_view(
                    entity_id,
                    self.cached_style.is_some(),
                    global_id,
                    element,
                    window,
                    cx,
                );
            }
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::Paint,
            );
        } else {
            // Stateless path: just paint the element.
            paint_component(std::any::type_name::<V>(), element, window, cx);
        }
    }
}

/// A view that renders nothing
pub struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[inline(never)]
fn request_layout_view(
    entity_id: EntityId,
    cached_style: Option<&StyleRefinement>,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, Option<AnyElement>) {
    window.with_rendered_view(entity_id, |window| {
        let caching_disabled = window.is_inspector_picking(cx);
        match cached_style {
            Some(style) if !caching_disabled => {
                let mut root_style = Style::default();
                root_style.refine(style);
                let layout_id = window.request_layout(root_style, None, cx);
                (layout_id, None)
            }
            _ => {
                let mut element = render(window, cx);
                let layout_id = element.request_layout(window, cx);
                (layout_id, Some(element))
            }
        }
    })
}

#[inline(never)]
fn request_layout_component(
    name: &'static str,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, Option<AnyElement>) {
    window.with_id(ElementId::from(name), |window| {
        let mut element = render(window, cx);
        let layout_id = element.request_layout(window, cx);
        (layout_id, Some(element))
    })
}

#[inline(never)]
fn prepaint_view(
    entity_id: EntityId,
    global_id: Option<&GlobalElementId>,
    bounds: Bounds<Pixels>,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> Option<AnyElement> {
    window.set_view_id(entity_id);
    window.with_rendered_view(entity_id, |window| {
        if let Some(mut element) = element.take() {
            element.prepaint(window, cx);
            return Some(element);
        }

        window.with_element_state::<ViewElementState, _>(
            global_id.unwrap(),
            |element_state, window| {
                let content_mask = window.content_mask();
                let text_style = window.text_style();
                let opacity = window.element_opacity();

                // Opacity is compared by bits so that a NaN opacity still matches itself
                // and the view keeps using its cache.
                if let Some(mut element_state) = element_state
                    && element_state.cache_key.bounds == bounds
                    && element_state.cache_key.content_mask == content_mask
                    && element_state.cache_key.text_style == text_style
                    && element_state.cache_key.opacity.to_bits() == opacity.to_bits()
                    && !window.dirty_views.contains(&entity_id)
                    && !window.refreshing
                {
                    let prepaint_start = window.prepaint_index();
                    window.reuse_prepaint(element_state.prepaint_range.clone());
                    cx.entities
                        .extend_accessed(element_state.accessed_entities.iter().copied());
                    let prepaint_end = window.prepaint_index();
                    element_state.prepaint_range = prepaint_start..prepaint_end;

                    return (None, element_state);
                }

                let refreshing = mem::replace(&mut window.refreshing, true);
                let prepaint_start = window.prepaint_index();
                let (element, accessed_entities) = cx.detect_accessed_entities(|cx| {
                    let mut element = render(window, cx);
                    element.layout_as_root(Size::<AvailableSpace>::from(bounds.size), window, cx);
                    element.prepaint_at(bounds.origin, window, cx);
                    element
                });

                let prepaint_end = window.prepaint_index();
                window.refreshing = refreshing;

                (
                    Some(element),
                    ViewElementState {
                        accessed_entities,
                        prepaint_range: prepaint_start..prepaint_end,
                        paint_range: PaintIndex::default()..PaintIndex::default(),
                        cache_key: ViewElementCacheKey {
                            bounds,
                            content_mask,
                            text_style,
                            opacity,
                        },
                    },
                )
            },
        )
    })
}

/// PANTHER: the bounds and the clip of a `hitbox` of a layer that moved by `offset` and is clipped by `mask`.
fn placed(
    hitbox: &Hitbox,
    offset: Point<Pixels>,
    mask: &ContentMask<Pixels>,
) -> (Bounds<Pixels>, ContentMask<Pixels>) {
    let clip = hitbox.content_mask.moved(offset).intersect(mask);
    (hitbox.bounds + offset, clip)
}

/// PANTHER: puts what was `recorded` into the frame, moved by `offset` and clipped by `mask`.
fn place_hitboxes(
    frame: &mut [Hitbox],
    recorded: &[Hitbox],
    offset: Point<Pixels>,
    mask: &ContentMask<Pixels>,
) {
    for (hitbox, recorded) in frame.iter_mut().zip(recorded) {
        (hitbox.bounds, hitbox.content_mask) = placed(recorded, offset, mask);
    }
}

/// PANTHER: which of the `recorded` hitboxes contain `pointer`, moved by `offset` and clipped by `mask`.
fn pointed(
    recorded: &[Hitbox],
    offset: Point<Pixels>,
    mask: &ContentMask<Pixels>,
    pointer: Point<Pixels>,
) -> Vec<usize> {
    let contains = |hitbox| {
        let (bounds, clip) = placed(hitbox, offset, mask);
        bounds.intersect(&clip.bounds).contains(&pointer)
    };
    (0..recorded.len())
        .filter(|&i| contains(&recorded[i]))
        .collect()
}

#[inline(never)]
fn prepaint_layer(
    entity_id: EntityId,
    global_id: &GlobalElementId,
    bounds: Bounds<Pixels>,
    moving: bool,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> Option<AnyElement> {
    window.set_view_id(entity_id);
    window.with_rendered_view(entity_id, |window| {
        window.with_element_state::<LayerState, _>(global_id, |state, window| {
            let mask = window.content_mask();
            let text_style = window.text_style();
            let scale = window.scale_factor();
            let start = window.prepaint_index();
            let pointer = window.mouse_position();
            let shift = |state: &LayerState| state.offset(bounds.origin).map(|v| px(v.0 / scale));

            if let Some(mut state) = state
                && moving
                && window.only_redrawn()
                && !window.press_taken
                && !state.pinned
                && state.painted.is_some()
                && state.size == bounds.size
                && state.scale == scale
                && state.text_style == text_style
                // The ranges are those of the last frame, so it must have been drawn in it.
                && state.frame + 1 == window.frame_number
                && !window.dirty_views.contains(&entity_id)
                && !window.any_notified(&state.accessed_entities)
                && state.pointed == pointed(&state.hitboxes, shift(&state), &mask, pointer)
            {
                window.layers_moved |= bounds.origin != state.origin;
                window.reuse_prepaint(state.prepaint_range.clone());
                cx.entities
                    .extend_accessed(state.accessed_entities.iter().copied());
                state.prepaint_range = start..window.prepaint_index();
                place_hitboxes(
                    window.hitboxes_mut(&state.prepaint_range),
                    &state.hitboxes,
                    shift(&state),
                    &mask,
                );
                state.frame = window.frame_number;
                return (None, state);
            }

            let refreshing = mem::replace(&mut window.refreshing, true);
            let outer_pinned = mem::take(&mut window.layer_pinned);
            let (element, accessed_entities) = cx.detect_accessed_entities(|cx| {
                let mut prepaint = |window: &mut Window| {
                    let mut element = render(window, cx);
                    element.layout_as_root(Size::<AvailableSpace>::from(bounds.size), window, cx);
                    element.prepaint_at(bounds.origin, window, cx);
                    element
                };
                match moving {
                    // The opacity is that of the painting below, which cached views in it are compared with.
                    true => {
                        let opacity = mem::replace(&mut window.element_opacity, 1.0);
                        let element = window.without_content_mask(prepaint);
                        window.element_opacity = opacity;
                        element
                    }
                    false => prepaint(window),
                }
            });
            window.refreshing = refreshing;

            let prepaint_range = start..window.prepaint_index();
            let mut hitboxes = Vec::new();
            let mut pinned = window.layer_pinned;
            window.layer_pinned |= outer_pinned;
            if moving {
                let frame = window.hitboxes_mut(&prepaint_range);
                hitboxes = frame.to_vec();
                place_hitboxes(frame, &hitboxes, Point::default(), &mask);
                pinned |= window.clip_deferred(&prepaint_range, &mask);
            }
            let state = LayerState {
                origin: bounds.origin,
                size: bounds.size,
                text_style,
                scale,
                moving,
                pointed: pointed(&hitboxes, Point::default(), &mask, pointer),
                hitboxes,
                painted: None,
                pinned,
                accessed_entities,
                drawn_at: bounds.origin,
                frame: window.frame_number,
                prepaint_range,
                paint_range: PaintIndex::default()..PaintIndex::default(),
            };
            (Some(element), state)
        })
    })
}

#[inline(never)]
fn paint_layer(
    entity_id: EntityId,
    global_id: &GlobalElementId,
    bounds: Bounds<Pixels>,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_rendered_view(entity_id, |window| {
        window.with_element_state::<LayerState, _>(global_id, |state, window| {
            let mut state = state.unwrap();
            let start = window.paint_index();
            if let Some(element) = element {
                let refreshing = mem::replace(&mut window.refreshing, true);
                if state.moving && window.can_record() {
                    let opacity = mem::replace(&mut window.element_opacity, 1.0);
                    let scene = mem::take(&mut window.next_frame.scene);
                    window.without_content_mask(|window| element.paint(window, cx));
                    let recorded = mem::replace(&mut window.next_frame.scene, scene);
                    window.element_opacity = opacity;
                    state.painted = Some(recorded.into_recording());
                } else {
                    element.paint(window, cx);
                }
                window.refreshing = refreshing;
            } else {
                let moved = bounds.origin - state.drawn_at;
                window.reuse_paint_records(state.paint_range.clone(), moved);
            }
            if let Some(painted) = &state.painted {
                let by = window.moved(state.offset(bounds.origin));
                window.next_frame.scene.replay_moved(painted, &by);
            }
            state.drawn_at = bounds.origin;
            state.paint_range = start..window.paint_index();
            ((), state)
        })
    })
}

#[inline(never)]
fn prepaint_component(
    name: &'static str,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    window.with_id(ElementId::from(name), |window| {
        element.as_mut().unwrap().prepaint(window, cx);
    });
    Some(element.take().unwrap())
}

#[inline(never)]
fn paint_view(
    entity_id: EntityId,
    cached: bool,
    global_id: Option<&GlobalElementId>,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_rendered_view(entity_id, |window| {
        let caching_disabled = window.is_inspector_picking(cx);
        if cached && !caching_disabled {
            window.with_element_state::<ViewElementState, _>(
                global_id.unwrap(),
                |element_state, window| {
                    let mut element_state = element_state.unwrap();

                    let paint_start = window.paint_index();
                    let opacity = window.element_opacity();

                    // Prepaint can only predict the opacity paint applies: an ancestor's
                    // hover or drag-over style depends on this frame's hit test, which
                    // isn't known until prepaint finishes. The key records what was
                    // actually painted, and output replayed under a different opacity is
                    // redrawn on the next frame.
                    if let Some(element) = element {
                        let refreshing = mem::replace(&mut window.refreshing, true);
                        let ((), accessed_entities) =
                            cx.detect_accessed_entities(|cx| element.paint(window, cx));
                        element_state.accessed_entities.extend(accessed_entities);
                        window.refreshing = refreshing;
                        element_state.cache_key.opacity = opacity;
                    } else {
                        window.reuse_paint(element_state.paint_range.clone());
                        if element_state.cache_key.opacity.to_bits() != opacity.to_bits() {
                            window.request_animation_frame();
                        }
                    }

                    let paint_end = window.paint_index();
                    element_state.paint_range = paint_start..paint_end;

                    ((), element_state)
                },
            )
        } else {
            element.as_mut().unwrap().paint(window, cx);
        }
    });
}

#[inline(never)]
fn paint_component(
    name: &'static str,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_id(ElementId::Name(name.into()), |window| {
        element.as_mut().unwrap().paint(window, cx);
    });
}

/// PANTHER: [`Entity::layer`].
#[cfg(test)]
mod layer_tests {
    use super::*;
    use crate::{
        AppContext as _, InteractiveElement as _, Modifiers, ParentElement as _, PlatformInput,
        Radians, StatefulInteractiveElement as _, Styled as _, TestAppContext, WindowHandle, black,
        blue, canvas, deferred, div, green, prelude::FluentBuilder as _, red, size,
    };

    /// Something of everything that is painted.
    #[derive(Default)]
    struct Page {
        renders: usize,
        clicks: usize,
        popover: bool,
        pinned: bool,
        /// The button takes its press.
        takes_press: bool,
        /// How often it had been rendered when the last press reached the button.
        pressed: usize,
        model: Option<Entity<usize>>,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            if let Some(model) = &self.model {
                model.read(cx);
            }
            let pinned = self.pinned;
            let shapes = canvas(
                move |_, window, _| {
                    if pinned {
                        window.pin_layer();
                    }
                },
                |bounds, _, window, _| {
                    let quad = crate::fill(bounds, red());
                    window.with_rotation(bounds.center(), Radians(0.3), |window| {
                        window.paint_quad(quad)
                    });
                    let mut path = crate::PathBuilder::fill();
                    path.move_to(bounds.origin);
                    path.line_to(bounds.top_right());
                    path.line_to(bounds.bottom_right());
                    window.paint_path(path.build().unwrap(), green());
                    let line = crate::UnderlineStyle {
                        thickness: px(1.),
                        color: Some(blue()),
                        wavy: false,
                    };
                    window.paint_underline(bounds.origin, bounds.size.width, &line);
                },
            );
            div()
                .size_full()
                .p(px(7.3))
                .child(
                    div()
                        .id("button")
                        .w(px(60.))
                        .h(px(20.))
                        .bg(blue())
                        .border_1()
                        .border_color(red())
                        .rounded(px(4.))
                        .shadow_md()
                        .on_mouse_down(
                            crate::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.pressed = this.renders;
                                if this.takes_press {
                                    cx.stop_propagation();
                                }
                            }),
                        )
                        .on_click(cx.listener(|this, _, _, _| this.clicks += 1)),
                )
                .child(shapes.size(px(30.)))
                .child(
                    div()
                        .opacity(0.5)
                        .opacity_group()
                        .size(px(20.))
                        .bg(red())
                        .child(div().size(px(10.)).bg(green())),
                )
                // Wider than the page, and partly outside its own clip.
                .child(
                    div()
                        .w(px(500.))
                        .h(px(30.))
                        .rounded(px(9.))
                        .overflow_hidden()
                        .clip_rounded()
                        .child(div().w(px(400.)).h(px(50.)).bg(black())),
                )
                .when(self.popover, |page| {
                    page.child(deferred(div().size(px(10.)).bg(red())))
                })
        }
    }

    struct Root {
        page: Entity<Page>,
        x: f32,
        opacity: f32,
        moving: bool,
    }

    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(200.))
                .h(px(150.))
                .overflow_hidden()
                .rounded(px(12.))
                .clip_rounded()
                .child(
                    div()
                        .absolute()
                        .left(px(self.x))
                        .size_full()
                        .opacity(self.opacity)
                        .child(
                            self.page
                                .clone()
                                .layer(StyleRefinement::default().size_full(), self.moving),
                        ),
                )
        }
    }

    fn open(cx: &mut TestAppContext, scale: f32) -> WindowHandle<Root> {
        let window = cx.add_window(|_, cx| Root {
            page: cx.new(|_| Page::default()),
            x: 40.,
            opacity: 0.8,
            moving: true,
        });
        cx.simulate_window_scale_factor_change(window.into(), scale);
        window
    }

    /// Draws with the page at `x`, and returns what the frame shows and reacts to.
    fn draw(
        window: WindowHandle<Root>,
        cx: &mut TestAppContext,
        x: f32,
        opacity: f32,
        moving: bool,
    ) -> String {
        cx.update_window(window.into(), |root, window, cx| {
            let root = root.downcast::<Root>().unwrap();
            root.update(cx, |root, _| {
                (root.x, root.opacity, root.moving) = (x, opacity, moving)
            });
            window.redraw_view(root.entity_id());
            window.draw(cx).clear(cx);
            let frame = &window.rendered_frame;
            let hitboxes: Vec<_> = frame
                .hitboxes
                .iter()
                .map(|h| (h.bounds, h.content_mask))
                .collect();
            rounded(&format!("{}\n{hitboxes:?}", dump(&frame.scene)))
        })
        .unwrap()
    }

    /// `text` with its numbers rounded: what was moved differs from what was painted there in the last bits.
    fn rounded(text: &str) -> String {
        let (mut out, mut number) = (String::new(), String::new());
        for c in text.chars().chain(['\n']) {
            if c.is_ascii_digit() || c == '.' {
                number.push(c);
                continue;
            }
            match number.parse::<f32>() {
                Ok(value) => out.push_str(&format!("{value:.2}")),
                Err(_) => out.push_str(&number),
            }
            number.clear();
            out.push(c);
        }
        out
    }

    fn dump(scene: &crate::Scene) -> String {
        // As the renderers read them.
        let (mut paints, mut curves, mut tiles) = (Vec::new(), Vec::new(), Vec::new());
        for path in &scene.paths {
            path.append_to(&mut paints, &mut curves, &mut tiles);
        }
        let paths = (paints, curves, tiles);
        let groups: Vec<_> = scene
            .groups
            .iter()
            .map(|g| (g.order, g.opacity, g.bounds, dump(&g.scene)))
            .collect();
        format!(
            "{:?}\n{:?}\n{:?}\n{:?}\n{groups:?}",
            scene.quads, scene.shadows, paths, scene.underlines
        )
    }

    fn renders(window: WindowHandle<Root>, cx: &mut TestAppContext) -> usize {
        window
            .update(cx, |root, _, cx| root.page.read(cx).renders)
            .unwrap()
    }

    #[gpui::test]
    fn a_moved_layer_is_what_rendering_it_there_gives(cx: &mut TestAppContext) {
        for scale in [1., 2., 0.5] {
            let window = open(cx, scale);
            draw(window, cx, 40., 0.8, true);
            // Out of the clip on both sides, and back.
            for (x, opacity) in [(24., 0.5), (-60., 1.), (150., 0.1), (-190., 0.3), (0., 1.)] {
                let before = renders(window, cx);
                let moved = draw(window, cx, x, opacity, true);
                assert_eq!(renders(window, cx), before, "reused at {x}, scale {scale}");
                let rendered = draw(window, cx, x, opacity, false);
                assert_eq!(renders(window, cx), before + 1);
                assert_eq!(moved, rendered, "at {x}, scale {scale}");
                draw(window, cx, 40., 0.8, true);
            }
        }
    }

    #[gpui::test]
    fn a_layer_moves_by_whole_device_pixels(cx: &mut TestAppContext) {
        let window = open(cx, 2.);
        draw(window, cx, 40., 1., true);
        let between = draw(window, cx, 41.2, 1., true);
        assert_eq!(between, draw(window, cx, 41., 1., true));
        assert_ne!(between, draw(window, cx, 41.5, 1., true));
    }

    #[gpui::test]
    fn a_layer_is_rendered_again_when_its_contents_may_differ(cx: &mut TestAppContext) {
        let window = open(cx, 1.);
        draw(window, cx, 40., 1., true);
        let page = window.update(cx, |root, _, _| root.page.clone()).unwrap();
        let mut before = renders(window, cx);
        // What changes also draws a frame, before the page moves.
        let mut expect = |cx: &mut TestAppContext, x: f32, rendered: bool, why: &str| {
            draw(window, cx, x, 1., true);
            assert_eq!(renders(window, cx) - before, rendered as usize, "{why}");
            before = renders(window, cx);
        };
        expect(cx, 41., false, "moved");
        page.update(cx, |_, cx| cx.notify());
        expect(cx, 43.5, true, "notified");
        window
            .update(cx, |_, window, _| window.redraw_view(page.entity_id()))
            .unwrap();
        expect(cx, 44.5, true, "asked for the next frame of an animation");
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        expect(cx, 45.5, true, "the window was refreshed");
        cx.simulate_window_scale_factor_change(window.into(), 2.);
        expect(cx, 46.5, true, "another scale");
        let model = cx.new(|_| 0);
        page.update(cx, |page, cx| {
            page.model = Some(model.clone());
            cx.notify();
        });
        expect(cx, 47., true, "notified");
        expect(cx, 48., false, "moved");
        model.update(cx, |_, cx| cx.notify());
        expect(cx, 49., true, "something it read was notified");
        page.update(cx, |page, cx| {
            page.popover = true;
            cx.notify();
        });
        // It is rendered both for the change and for the movement.
        draw(window, cx, 50., 1., true);
        before = renders(window, cx);
        draw(window, cx, 51., 1., true);
        assert_eq!(
            renders(window, cx) - before,
            1,
            "a popover is painted outside the layer"
        );
    }

    #[gpui::test]
    fn a_moved_layer_is_clicked_where_it_is(cx: &mut TestAppContext) {
        let window = open(cx, 1.);
        draw(window, cx, 100., 1., true);
        let before = renders(window, cx);
        draw(window, cx, 0., 1., true);
        assert_eq!(renders(window, cx), before);
        let page = window.update(cx, |root, _, _| root.page.clone()).unwrap();
        let mut cx = crate::VisualTestContext::from_window(window.into(), cx);
        cx.simulate_click(crate::point(px(20.), px(15.)), Modifiers::default());
        assert_eq!(page.read_with(&cx, |page, _| page.clicks), 1);
        cx.simulate_click(crate::point(px(120.), px(15.)), Modifiers::default());
        assert_eq!(
            page.read_with(&cx, |page, _| page.clicks),
            1,
            "where it was"
        );
    }

    #[gpui::test]
    fn a_layer_follows_the_pointer_and_what_holds_the_press(cx: &mut TestAppContext) {
        let window = open(cx, 1.);
        let page = window.update(cx, |root, _, _| root.page.clone()).unwrap();
        let send = |cx: &mut TestAppContext, event: PlatformInput| {
            cx.update_window(window.into(), |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .unwrap();
        };
        let position = crate::point(px(60.), px(15.));
        let hover = PlatformInput::MouseMove(crate::MouseMoveEvent {
            position,
            ..Default::default()
        });
        let down = PlatformInput::MouseDown(crate::MouseDownEvent {
            button: crate::MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        });
        let up = PlatformInput::MouseUp(crate::MouseUpEvent {
            button: crate::MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        });
        send(cx, hover);
        draw(window, cx, 40., 1., true);
        let mut before = renders(window, cx);
        let mut expect = |cx: &mut TestAppContext, rendered: usize, why: &str| {
            assert_eq!(renders(window, cx) - before, rendered, "{why}");
            before = renders(window, cx);
        };
        // The button is 60 wide and 7.3 from the edge of the page.
        draw(window, cx, 45., 1., true);
        expect(cx, 0, "the pointer is still in the button");
        draw(window, cx, 80., 1., true);
        expect(cx, 1, "the button left the pointer");
        draw(window, cx, 40., 1., true);
        expect(cx, 1, "the button came under the pointer");

        // The button redraws the page after a press and a release, so what is counted is how often the page was rendered
        // before the press reached it, and in the second of two movements.
        let press = |cx: &mut TestAppContext, taken: bool| {
            let before = page.update(cx, |page, _| {
                page.takes_press = taken;
                page.renders
            });
            send(cx, down.clone());
            page.read_with(cx, |page, _| page.pressed) - before
        };
        let moved = |cx: &mut TestAppContext, x: f32| {
            draw(window, cx, x, 1., true);
            let before = renders(window, cx);
            draw(window, cx, x + 1., 1., true);
            renders(window, cx) - before
        };
        assert_eq!(press(cx, false), 0, "pressed where it was rendered");
        assert_eq!(moved(cx, 41.), 0, "nothing took the press");
        send(cx, up.clone());
        assert_eq!(moved(cx, 43.), 0, "released");
        assert_eq!(press(cx, true), 1, "rendered where it is before the press");
        assert_eq!(moved(cx, 45.), 1, "the button holds the press");
        send(cx, up.clone());
        assert_eq!(moved(cx, 47.), 0, "released");

        page.update(cx, |page, _| page.pinned = true);
        window.update(cx, |_, window, _| window.refresh()).unwrap();
        assert_eq!(moved(cx, 49.), 1, "tells where it is");
    }

    #[gpui::test]
    fn only_redrawn_tells_a_movement_from_a_change(cx: &mut TestAppContext) {
        struct Probe(Vec<bool>);
        impl Render for Probe {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.0.push(window.only_redrawn());
                div().size(size(px(1.), px(1.)).width)
            }
        }
        let window = cx.add_window(|_, _| Probe(Vec::new()));
        let id = window.update(cx, |_, _, cx| cx.entity_id()).unwrap();
        let mut frame = |cx: &mut TestAppContext, change: &dyn Fn(&mut Window, &mut App)| {
            cx.update_window(window.into(), |_, window, cx| {
                change(window, cx);
                window.draw(cx).clear(cx);
            })
            .unwrap();
            window
                .update(cx, |probe, _, _| *probe.0.last().unwrap())
                .unwrap()
        };
        assert!(!frame(cx, &|window, _| window.refresh()));
        assert!(frame(cx, &|window, _| window.redraw_view(id)));
        assert!(!frame(cx, &|_, cx| App::notify(cx, id)));
        assert!(!frame(cx, &|window, cx| {
            window.redraw_view(id);
            App::notify(cx, id);
        }));
        assert!(frame(cx, &|window, _| window.redraw_view(id)));
    }
}
