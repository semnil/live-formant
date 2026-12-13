#include "live_formant.h"
#import <AppKit/AppKit.h>
#include <cmath>

static NSString *str(const uint8_t *s) {
  return [NSString stringWithUTF8String:reinterpret_cast<const char *>(s)];
}
static NSColor *rgb(uint32_t c) {
  return [NSColor colorWithSRGBRed:((c >> 16) & 255) / 255.
                             green:((c >> 8) & 255) / 255.
                              blue:(c & 255) / 255.
                             alpha:1];
}
static void paint(const LFDraw &d) {
  auto col = rgb(d.color);
  [col set];
  NSRect box = NSMakeRect(d.x, d.y, d.w, d.h);
  switch (d.kind) {
  case 0:
  case 3: {
    auto path = [NSBezierPath bezierPathWithRoundedRect:box
                                                xRadius:d.r
                                                yRadius:d.r];
    if (d.kind == 3) {
      path.lineWidth = d.size;
      [path stroke];
    } else if (d.end_color != d.color) {
      NSGradient *g =
          [[NSGradient alloc] initWithStartingColor:col
                                        endingColor:rgb(d.end_color)];
      [g drawInBezierPath:path angle:90];
    } else
      [path fill];
    break;
  }
  case 1:
  case 4: {
    NSBezierPath *p = [NSBezierPath bezierPath];
    [p moveToPoint:NSMakePoint(d.x, d.y)];
    if (d.kind == 4) {
      [p lineToPoint:NSMakePoint(d.x + d.w, d.y + d.h)];
      [p lineToPoint:NSMakePoint(d.x - d.w, d.y + d.h)];
      [p closePath];
      [p fill];
    } else {
      [p lineToPoint:NSMakePoint(d.w, d.h)];
      p.lineWidth = d.size;
      p.lineCapStyle = NSLineCapStyleRound;
      [p stroke];
    }
    break;
  }
  case 2: {
    bool bold = d.style & 8;
    NSString *face =
        d.style & 4 ? (bold ? @"Menlo-Bold" : @"Menlo")
                    : (bold ? @"AvenirNext-DemiBold" : @"AvenirNext-Medium");
    auto font = [NSFont fontWithName:face size:d.size]
                    ?: [NSFont systemFontOfSize:d.size];
    NSDictionary *attr =
        @{NSFontAttributeName : font, NSForegroundColorAttributeName : col};
    NSString *t = str(d.text);
    NSSize size = [t sizeWithAttributes:attr];
    CGFloat x =
        d.x - (d.style & 1 ? size.width / 2 : (d.style & 2 ? size.width : 0));
    [t drawAtPoint:NSMakePoint(x, d.y - size.height / 2) withAttributes:attr];
    break;
  }
  }
}
using Poll = void (*)(void *);
@interface LFPanel : NSView
@property void *model;
@property void *context;
@property Poll poll;
@property(strong) NSTimer *timer;
@property(copy) NSString *lastStatus;
- (void)tick;
@end

@interface LFItem : NSView
@property int32_t index;
@property BOOL pressed;
@property BOOL keyPressed;
@end
@implementation LFItem
- (LFPanel *)panel {
  return (LFPanel *)self.superview;
}
- (BOOL)isFlipped {
  return YES;
}
- (BOOL)acceptsFirstResponder {
  return _index < 9;
}
- (BOOL)canBecomeKeyView {
  return _index < 9;
}
- (LFAccess)info {
  LFAccess a{};
  lf_model_access(self.panel.model, _index, &a);
  return a;
}
- (void)emit:(uint32_t)action event:(NSEvent *)ev value:(double)value {
  auto panel = self.panel;
  auto p = ev ? [panel convertPoint:ev.locationInWindow fromView:nil]
              : NSMakePoint(value, 0);
  lf_model_input(panel.model, action, _index, p.x, p.y,
                 (ev.modifierFlags & NSEventModifierFlagShift) != 0);
  panel.needsDisplay = YES;
}
- (BOOL)becomeFirstResponder {
  if (![super becomeFirstResponder])
    return NO;
  [self scrollRectToVisible:self.bounds];
  [self emit:0 event:nil value:0];
  return YES;
}
- (BOOL)resignFirstResponder {
  _pressed = _keyPressed = NO;
  lf_model_input(self.panel.model, 0, -1, 0, 0, false);
  self.panel.needsDisplay = YES;
  return [super resignFirstResponder];
}
- (void)mouseDown:(NSEvent *)e {
  if (_index >= 9)
    return;
  [self.window makeFirstResponder:self];
  _pressed = YES;
  [self emit:1 event:e value:0];
}
- (void)mouseDragged:(NSEvent *)e {
  if (_pressed)
    [self emit:2 event:e value:0];
}
- (void)mouseUp:(NSEvent *)e {
  if (!_pressed)
    return;
  _pressed = NO;
  if (NSPointInRect([self convertPoint:e.locationInWindow fromView:nil],
                    self.bounds))
    [self emit:3 event:e value:0];
  [self emit:4 event:e value:0];
}
- (void)keyDown:(NSEvent *)e {
  if (e.modifierFlags &
      (NSEventModifierFlagCommand | NSEventModifierFlagControl |
       NSEventModifierFlagOption)) {
    [super keyDown:e];
    return;
  }
  if (e.keyCode == 48) {
    if (e.modifierFlags & NSEventModifierFlagShift)
      [self.window selectPreviousKeyView:self];
    else
      [self.window selectNextKeyView:self];
    return;
  }
  if (e.keyCode == 53 && (_pressed || _keyPressed)) {
    _pressed = _keyPressed = NO;
    [self emit:5 event:nil value:0];
    return;
  }
  int action = 0;
  if (_index % 2) {
    switch (e.keyCode) {
    case 126:
    case 124:
      action = 6;
      break;
    case 125:
    case 123:
      action = 7;
      break;
    case 116:
      action = 8;
      break;
    case 121:
      action = 9;
      break;
    case 115:
      action = 10;
      break;
    case 119:
      action = 11;
      break;
    }
  } else if (e.keyCode == 49 || e.keyCode == 36 || e.keyCode == 76) {
    _keyPressed = YES;
    return;
  }
  if (action) {
    _keyPressed = YES;
    [self emit:action event:e value:0];
  } else
    [super keyDown:e];
}
- (void)keyUp:(NSEvent *)e {
  if (!_keyPressed) {
    [super keyUp:e];
    return;
  }
  _keyPressed = NO;
  if (!(_index % 2))
    [self emit:3 event:e value:0];
  [self emit:4 event:e value:0];
}
- (BOOL)isAccessibilityElement {
  return YES;
}
- (NSString *)accessibilityRole {
  return _index >= 9 ? NSAccessibilityStaticTextRole
                     : (_index == 0 ? NSAccessibilityCheckBoxRole
                                    : (_index % 2 ? NSAccessibilitySliderRole
                                                  : NSAccessibilityButtonRole));
}
- (NSString *)accessibilityLabel {
  auto a = [self info];
  return str(a.name);
}
- (id)accessibilityValue {
  auto a = [self info];
  return _index >= 9 ? str(a.description) : @(a.value);
}
- (NSString *)accessibilityValueDescription {
  auto a = [self info];
  return str(a.description);
}
- (id)accessibilityMinValue {
  return @([self info].minimum);
}
- (id)accessibilityMaxValue {
  return @([self info].maximum);
}
- (void)setAccessibilityValue:(id)v {
  if (_index >= 9 || ![v respondsToSelector:@selector(doubleValue)])
    return;
  if (_index % 2)
    [self emit:12 event:nil value:[v doubleValue]];
  else if (!_index && [v boolValue] != ([self info].value != 0))
    [self emit:3 event:nil value:0];
  [self emit:4 event:nil value:0];
}
- (BOOL)accessibilityPerformPress {
  if (_index >= 9 || _index % 2)
    return NO;
  [self emit:3 event:nil value:0];
  return YES;
}
- (BOOL)adjust:(int)action {
  if (_index >= 9 || !(_index % 2))
    return NO;
  [self emit:action event:nil value:0];
  [self emit:4 event:nil value:0];
  return YES;
}
- (BOOL)accessibilityPerformIncrement {
  return [self adjust:6];
}
- (BOOL)accessibilityPerformDecrement {
  return [self adjust:7];
}
@end
@implementation LFPanel
- (BOOL)isFlipped {
  return YES;
}
- (void)drawRect:(NSRect)dirty {
  const LFDraw *scene = nullptr;
  auto n = lf_model_scene(_model, &scene);
  for (int i = 0; i < n; i++)
    paint(scene[i]);
}
- (void)tick {
  if (_poll)
    _poll(_context);
  LFAccess a{};
  if (!lf_model_access(_model, 10, &a) &&
      ![_lastStatus isEqualToString:str(a.name)]) {
    self.lastStatus = str(a.name);
    if (self.subviews.count > 10)
      NSAccessibilityPostNotification(self.subviews[10],
                                      NSAccessibilityValueChangedNotification);
  }
  self.needsDisplay = YES;
}
- (void)viewDidMoveToWindow {
  [[NSNotificationCenter defaultCenter] removeObserver:self];
  if (self.window)
    [[NSNotificationCenter defaultCenter]
        addObserver:self
           selector:@selector(lost:)
               name:NSWindowDidResignKeyNotification
             object:self.window];
}
- (void)lost:(NSNotification *)note {
  for (LFItem *v in self.subviews) {
    v.pressed = v.keyPressed = NO;
  }
  lf_model_input(_model, 4, -1, 0, 0, false);
}
- (void)dealloc {
  [_timer invalidate];
  lf_model_destroy(_model);
}
@end
static LFPanel *panel(void *v) {
  return (LFPanel *)((__bridge NSScrollView *)v).documentView;
}
uint32_t lf_locale() {
  return [[NSLocale.preferredLanguages.firstObject lowercaseString]
             hasPrefix:@"ja"]
             ? 1
             : 0;
}
int32_t lf_view_create(void *parent, double scale, uint32_t locale,
                       const LFSink *sink, void **out) {
  if (!parent || !out || !sink || scale != 1. || ![NSThread isMainThread])
    return -1;
  LFPanel *p = [[LFPanel alloc] initWithFrame:NSMakeRect(0, 0, 760, 488)];
  p.model = lf_model_create(locale, sink);
  if (!p.model)
    return -1;
  p.context = sink->context;
  LFItem *prev = nil;
  for (int i = 0; i < 11; i++) {
    LFAccess a{};
    lf_model_access(p.model, i, &a);
    auto b = a.bounds;
    LFItem *item =
        [[LFItem alloc] initWithFrame:NSMakeRect(b[0], b[1], b[2], b[3])];
    item.index = i;
    [p addSubview:item];
    if (i < 9) {
      prev.nextKeyView = item;
      prev = item;
    }
  }
  NSScrollView *s = [[NSScrollView alloc] initWithFrame:p.frame];
  s.documentView = p;
  s.drawsBackground = NO;
  s.autohidesScrollers = YES;
  [(__bridge NSView *)parent addSubview:s];
  *out = (__bridge_retained void *)s;
  __weak LFPanel *weak = p;
  p.timer = [NSTimer
      timerWithTimeInterval:(NSWorkspace.sharedWorkspace
                                     .accessibilityDisplayShouldReduceMotion
                                 ? 0.1
                                 : 1. / 30)
                    repeats:YES
                      block:^(NSTimer *) {
                        [weak tick];
                      }];
  [NSRunLoop.mainRunLoop addTimer:p.timer forMode:NSRunLoopCommonModes];
  return 0;
}
int32_t lf_view_destroy(void *v) {
  if (!v)
    return -1;
  NSScrollView *s = (__bridge_transfer NSScrollView *)v;
  LFPanel *p = (LFPanel *)s.documentView;
  [p.timer invalidate];
  p.poll = nullptr;
  [s removeFromSuperview];
  auto m = p.model;
  p.model = nullptr;
  lf_model_destroy(m);
  return 0;
}
int32_t lf_view_visible(void *v, bool visible) {
  if (!v)
    return -1;
  ((__bridge NSView *)v).hidden = !visible;
  return 0;
}
int32_t lf_view_resize(void *v, uint32_t w, uint32_t h, double scale) {
  if (!v || !w || !h || scale != 1.)
    return -1;
  NSScrollView *s = (__bridge NSScrollView *)v;
  s.hasHorizontalScroller = w < 760;
  s.hasVerticalScroller = h < 488;
  [s setFrameSize:NSMakeSize(w, h)];
  return 0;
}
int32_t lf_view_sync(void *v, const double *values, const LFDisplay *d) {
  return lf_model_sync(panel(v).model, values, d);
}
int32_t lf_view_stream(void *v, uint32_t state) {
  return state > 3 ? -1 : lf_model_stream(panel(v).model, state);
}
void lf_view_rejected(void *v) { lf_model_stream(panel(v).model, 4); }
void lf_view_recall(void *v) {
  lf_model_input(panel(v).model, 4, -1, 0, 0, false);
}
void lf_view_watch(void *v, Poll f) { panel(v).poll = f; }
