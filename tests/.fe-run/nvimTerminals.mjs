var __create = Object.create;
var __defProp = Object.defineProperty;
var __getOwnPropDesc = Object.getOwnPropertyDescriptor;
var __getOwnPropNames = Object.getOwnPropertyNames;
var __getProtoOf = Object.getPrototypeOf;
var __hasOwnProp = Object.prototype.hasOwnProperty;
var __esm = (fn, res, err) => function __init() {
  if (err) throw err[0];
  try {
    return fn && (res = (0, fn[__getOwnPropNames(fn)[0]])(fn = 0)), res;
  } catch (e) {
    throw err = [e], e;
  }
};
var __commonJS = (cb, mod) => function __require() {
  try {
    return mod || (0, cb[__getOwnPropNames(cb)[0]])((mod = { exports: {} }).exports, mod), mod.exports;
  } catch (e) {
    throw mod = 0, e;
  }
};
var __export = (target, all) => {
  for (var name in all)
    __defProp(target, name, { get: all[name], enumerable: true });
};
var __copyProps = (to, from, except, desc) => {
  if (from && typeof from === "object" || typeof from === "function") {
    for (let key of __getOwnPropNames(from))
      if (!__hasOwnProp.call(to, key) && key !== except)
        __defProp(to, key, { get: () => from[key], enumerable: !(desc = __getOwnPropDesc(from, key)) || desc.enumerable });
  }
  return to;
};
var __toESM = (mod, isNodeMode, target) => (target = mod != null ? __create(__getProtoOf(mod)) : {}, __copyProps(
  // If the importer is in node compatibility mode or this is not an ESM
  // file that has been converted to a CommonJS file using a Babel-
  // compatible transform (i.e. "__esModule" has not been set), then set
  // "default" to the CommonJS "module.exports" for node compatibility.
  isNodeMode || !mod || !mod.__esModule ? __defProp(target, "default", { value: mod, enumerable: true }) : target,
  mod
));

// src/lib/nvimTerminals.ts
var nvimTerminals_exports = {};
__export(nvimTerminals_exports, {
  DEFAULT_NVIM_TERMINAL: () => DEFAULT_NVIM_TERMINAL,
  DEFAULT_TERMINAL_SHELL: () => DEFAULT_TERMINAL_SHELL,
  NVIM_TERMINALS: () => NVIM_TERMINALS,
  SHELL_CHOICES: () => SHELL_CHOICES,
  nvimTerminalHint: () => nvimTerminalHint,
  nvimTerminalLabel: () => nvimTerminalLabel,
  opensInApp: () => opensInApp,
  resolveNvimTerminal: () => resolveNvimTerminal,
  shellLabel: () => shellLabel
});
function opensInApp(_v) {
  return true;
}
function resolveNvimTerminal(_v) {
  return DEFAULT_NVIM_TERMINAL;
}
function nvimTerminalLabel(_v) {
  return NVIM_TERMINALS[0].label;
}
function nvimTerminalHint(_v) {
  return NVIM_TERMINALS[0].hint;
}
function shellLabel(shell) {
  const s = shell.trim();
  return s ? s : "System default ($SHELL)";
}
var DEFAULT_NVIM_TERMINAL, NVIM_TERMINALS, SHELL_CHOICES, DEFAULT_TERMINAL_SHELL;
var init_nvimTerminals = __esm({
  "src/lib/nvimTerminals.ts"() {
    "use strict";
    DEFAULT_NVIM_TERMINAL = "inapp";
    NVIM_TERMINALS = [
      {
        id: "inapp",
        label: "This app\u2019s own panel",
        hint: "A terminal tab in the right pane \u2014 no other app needed"
      }
    ];
    SHELL_CHOICES = ["", "zsh", "bash", "fish", "nu", "elvish"];
    DEFAULT_TERMINAL_SHELL = "zsh";
  }
});

// node_modules/zustand/esm/vanilla.mjs
var createStoreImpl, createStore;
var init_vanilla = __esm({
  "node_modules/zustand/esm/vanilla.mjs"() {
    createStoreImpl = (createState) => {
      let state;
      const listeners = /* @__PURE__ */ new Set();
      const setState = (partial, replace) => {
        const nextState = typeof partial === "function" ? partial(state) : partial;
        if (!Object.is(nextState, state)) {
          const previousState = state;
          state = (replace != null ? replace : typeof nextState !== "object" || nextState === null) ? nextState : Object.assign({}, state, nextState);
          listeners.forEach((listener) => listener(state, previousState));
        }
      };
      const getState = () => state;
      const getInitialState = () => initialState;
      const subscribe = (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      };
      const destroy = () => {
        if ((import.meta.env ? import.meta.env.MODE : void 0) !== "production") {
          console.warn(
            "[DEPRECATED] The `destroy` method will be unsupported in a future version. Instead use unsubscribe function returned by subscribe. Everything will be garbage-collected if store is garbage-collected."
          );
        }
        listeners.clear();
      };
      const api2 = { setState, getState, getInitialState, subscribe, destroy };
      const initialState = state = createState(setState, getState, api2);
      return api2;
    };
    createStore = (createState) => createState ? createStoreImpl(createState) : createStoreImpl;
  }
});

// node_modules/react/cjs/react.production.js
var require_react_production = __commonJS({
  "node_modules/react/cjs/react.production.js"(exports) {
    "use strict";
    var REACT_ELEMENT_TYPE = /* @__PURE__ */ Symbol.for("react.transitional.element");
    var REACT_PORTAL_TYPE = /* @__PURE__ */ Symbol.for("react.portal");
    var REACT_FRAGMENT_TYPE = /* @__PURE__ */ Symbol.for("react.fragment");
    var REACT_STRICT_MODE_TYPE = /* @__PURE__ */ Symbol.for("react.strict_mode");
    var REACT_PROFILER_TYPE = /* @__PURE__ */ Symbol.for("react.profiler");
    var REACT_CONSUMER_TYPE = /* @__PURE__ */ Symbol.for("react.consumer");
    var REACT_CONTEXT_TYPE = /* @__PURE__ */ Symbol.for("react.context");
    var REACT_FORWARD_REF_TYPE = /* @__PURE__ */ Symbol.for("react.forward_ref");
    var REACT_SUSPENSE_TYPE = /* @__PURE__ */ Symbol.for("react.suspense");
    var REACT_MEMO_TYPE = /* @__PURE__ */ Symbol.for("react.memo");
    var REACT_LAZY_TYPE = /* @__PURE__ */ Symbol.for("react.lazy");
    var REACT_ACTIVITY_TYPE = /* @__PURE__ */ Symbol.for("react.activity");
    var MAYBE_ITERATOR_SYMBOL = Symbol.iterator;
    function getIteratorFn(maybeIterable) {
      if (null === maybeIterable || "object" !== typeof maybeIterable) return null;
      maybeIterable = MAYBE_ITERATOR_SYMBOL && maybeIterable[MAYBE_ITERATOR_SYMBOL] || maybeIterable["@@iterator"];
      return "function" === typeof maybeIterable ? maybeIterable : null;
    }
    var ReactNoopUpdateQueue = {
      isMounted: function() {
        return false;
      },
      enqueueForceUpdate: function() {
      },
      enqueueReplaceState: function() {
      },
      enqueueSetState: function() {
      }
    };
    var assign = Object.assign;
    var emptyObject = {};
    function Component(props, context, updater) {
      this.props = props;
      this.context = context;
      this.refs = emptyObject;
      this.updater = updater || ReactNoopUpdateQueue;
    }
    Component.prototype.isReactComponent = {};
    Component.prototype.setState = function(partialState, callback) {
      if ("object" !== typeof partialState && "function" !== typeof partialState && null != partialState)
        throw Error(
          "takes an object of state variables to update or a function which returns an object of state variables."
        );
      this.updater.enqueueSetState(this, partialState, callback, "setState");
    };
    Component.prototype.forceUpdate = function(callback) {
      this.updater.enqueueForceUpdate(this, callback, "forceUpdate");
    };
    function ComponentDummy() {
    }
    ComponentDummy.prototype = Component.prototype;
    function PureComponent(props, context, updater) {
      this.props = props;
      this.context = context;
      this.refs = emptyObject;
      this.updater = updater || ReactNoopUpdateQueue;
    }
    var pureComponentPrototype = PureComponent.prototype = new ComponentDummy();
    pureComponentPrototype.constructor = PureComponent;
    assign(pureComponentPrototype, Component.prototype);
    pureComponentPrototype.isPureReactComponent = true;
    var isArrayImpl = Array.isArray;
    function noop() {
    }
    var ReactSharedInternals = { H: null, A: null, T: null, S: null };
    var hasOwnProperty = Object.prototype.hasOwnProperty;
    function ReactElement(type, key, props) {
      var refProp = props.ref;
      return {
        $$typeof: REACT_ELEMENT_TYPE,
        type,
        key,
        ref: void 0 !== refProp ? refProp : null,
        props
      };
    }
    function cloneAndReplaceKey(oldElement, newKey) {
      return ReactElement(oldElement.type, newKey, oldElement.props);
    }
    function isValidElement(object) {
      return "object" === typeof object && null !== object && object.$$typeof === REACT_ELEMENT_TYPE;
    }
    function escape(key) {
      var escaperLookup = { "=": "=0", ":": "=2" };
      return "$" + key.replace(/[=:]/g, function(match) {
        return escaperLookup[match];
      });
    }
    var userProvidedKeyEscapeRegex = /\/+/g;
    function getElementKey(element, index) {
      return "object" === typeof element && null !== element && null != element.key ? escape("" + element.key) : index.toString(36);
    }
    function resolveThenable(thenable) {
      switch (thenable.status) {
        case "fulfilled":
          return thenable.value;
        case "rejected":
          throw thenable.reason;
        default:
          switch ("string" === typeof thenable.status ? thenable.then(noop, noop) : (thenable.status = "pending", thenable.then(
            function(fulfilledValue) {
              "pending" === thenable.status && (thenable.status = "fulfilled", thenable.value = fulfilledValue);
            },
            function(error) {
              "pending" === thenable.status && (thenable.status = "rejected", thenable.reason = error);
            }
          )), thenable.status) {
            case "fulfilled":
              return thenable.value;
            case "rejected":
              throw thenable.reason;
          }
      }
      throw thenable;
    }
    function mapIntoArray(children, array, escapedPrefix, nameSoFar, callback) {
      var type = typeof children;
      if ("undefined" === type || "boolean" === type) children = null;
      var invokeCallback = false;
      if (null === children) invokeCallback = true;
      else
        switch (type) {
          case "bigint":
          case "string":
          case "number":
            invokeCallback = true;
            break;
          case "object":
            switch (children.$$typeof) {
              case REACT_ELEMENT_TYPE:
              case REACT_PORTAL_TYPE:
                invokeCallback = true;
                break;
              case REACT_LAZY_TYPE:
                return invokeCallback = children._init, mapIntoArray(
                  invokeCallback(children._payload),
                  array,
                  escapedPrefix,
                  nameSoFar,
                  callback
                );
            }
        }
      if (invokeCallback)
        return callback = callback(children), invokeCallback = "" === nameSoFar ? "." + getElementKey(children, 0) : nameSoFar, isArrayImpl(callback) ? (escapedPrefix = "", null != invokeCallback && (escapedPrefix = invokeCallback.replace(userProvidedKeyEscapeRegex, "$&/") + "/"), mapIntoArray(callback, array, escapedPrefix, "", function(c) {
          return c;
        })) : null != callback && (isValidElement(callback) && (callback = cloneAndReplaceKey(
          callback,
          escapedPrefix + (null == callback.key || children && children.key === callback.key ? "" : ("" + callback.key).replace(
            userProvidedKeyEscapeRegex,
            "$&/"
          ) + "/") + invokeCallback
        )), array.push(callback)), 1;
      invokeCallback = 0;
      var nextNamePrefix = "" === nameSoFar ? "." : nameSoFar + ":";
      if (isArrayImpl(children))
        for (var i = 0; i < children.length; i++)
          nameSoFar = children[i], type = nextNamePrefix + getElementKey(nameSoFar, i), invokeCallback += mapIntoArray(
            nameSoFar,
            array,
            escapedPrefix,
            type,
            callback
          );
      else if (i = getIteratorFn(children), "function" === typeof i)
        for (children = i.call(children), i = 0; !(nameSoFar = children.next()).done; )
          nameSoFar = nameSoFar.value, type = nextNamePrefix + getElementKey(nameSoFar, i++), invokeCallback += mapIntoArray(
            nameSoFar,
            array,
            escapedPrefix,
            type,
            callback
          );
      else if ("object" === type) {
        if ("function" === typeof children.then)
          return mapIntoArray(
            resolveThenable(children),
            array,
            escapedPrefix,
            nameSoFar,
            callback
          );
        array = String(children);
        throw Error(
          "Objects are not valid as a React child (found: " + ("[object Object]" === array ? "object with keys {" + Object.keys(children).join(", ") + "}" : array) + "). If you meant to render a collection of children, use an array instead."
        );
      }
      return invokeCallback;
    }
    function mapChildren(children, func, context) {
      if (null == children) return children;
      var result = [], count = 0;
      mapIntoArray(children, result, "", "", function(child) {
        return func.call(context, child, count++);
      });
      return result;
    }
    function lazyInitializer(payload) {
      if (-1 === payload._status) {
        var ctor = payload._result;
        ctor = ctor();
        ctor.then(
          function(moduleObject) {
            if (0 === payload._status || -1 === payload._status)
              payload._status = 1, payload._result = moduleObject;
          },
          function(error) {
            if (0 === payload._status || -1 === payload._status)
              payload._status = 2, payload._result = error;
          }
        );
        -1 === payload._status && (payload._status = 0, payload._result = ctor);
      }
      if (1 === payload._status) return payload._result.default;
      throw payload._result;
    }
    var reportGlobalError = "function" === typeof reportError ? reportError : function(error) {
      if ("object" === typeof window && "function" === typeof window.ErrorEvent) {
        var event = new window.ErrorEvent("error", {
          bubbles: true,
          cancelable: true,
          message: "object" === typeof error && null !== error && "string" === typeof error.message ? String(error.message) : String(error),
          error
        });
        if (!window.dispatchEvent(event)) return;
      } else if ("object" === typeof process && "function" === typeof process.emit) {
        process.emit("uncaughtException", error);
        return;
      }
      console.error(error);
    };
    var Children = {
      map: mapChildren,
      forEach: function(children, forEachFunc, forEachContext) {
        mapChildren(
          children,
          function() {
            forEachFunc.apply(this, arguments);
          },
          forEachContext
        );
      },
      count: function(children) {
        var n = 0;
        mapChildren(children, function() {
          n++;
        });
        return n;
      },
      toArray: function(children) {
        return mapChildren(children, function(child) {
          return child;
        }) || [];
      },
      only: function(children) {
        if (!isValidElement(children))
          throw Error(
            "React.Children.only expected to receive a single React element child."
          );
        return children;
      }
    };
    exports.Activity = REACT_ACTIVITY_TYPE;
    exports.Children = Children;
    exports.Component = Component;
    exports.Fragment = REACT_FRAGMENT_TYPE;
    exports.Profiler = REACT_PROFILER_TYPE;
    exports.PureComponent = PureComponent;
    exports.StrictMode = REACT_STRICT_MODE_TYPE;
    exports.Suspense = REACT_SUSPENSE_TYPE;
    exports.__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE = ReactSharedInternals;
    exports.__COMPILER_RUNTIME = {
      __proto__: null,
      c: function(size) {
        return ReactSharedInternals.H.useMemoCache(size);
      }
    };
    exports.cache = function(fn) {
      return function() {
        return fn.apply(null, arguments);
      };
    };
    exports.cacheSignal = function() {
      return null;
    };
    exports.cloneElement = function(element, config, children) {
      if (null === element || void 0 === element)
        throw Error(
          "The argument must be a React element, but you passed " + element + "."
        );
      var props = assign({}, element.props), key = element.key;
      if (null != config)
        for (propName in void 0 !== config.key && (key = "" + config.key), config)
          !hasOwnProperty.call(config, propName) || "key" === propName || "__self" === propName || "__source" === propName || "ref" === propName && void 0 === config.ref || (props[propName] = config[propName]);
      var propName = arguments.length - 2;
      if (1 === propName) props.children = children;
      else if (1 < propName) {
        for (var childArray = Array(propName), i = 0; i < propName; i++)
          childArray[i] = arguments[i + 2];
        props.children = childArray;
      }
      return ReactElement(element.type, key, props);
    };
    exports.createContext = function(defaultValue) {
      defaultValue = {
        $$typeof: REACT_CONTEXT_TYPE,
        _currentValue: defaultValue,
        _currentValue2: defaultValue,
        _threadCount: 0,
        Provider: null,
        Consumer: null
      };
      defaultValue.Provider = defaultValue;
      defaultValue.Consumer = {
        $$typeof: REACT_CONSUMER_TYPE,
        _context: defaultValue
      };
      return defaultValue;
    };
    exports.createElement = function(type, config, children) {
      var propName, props = {}, key = null;
      if (null != config)
        for (propName in void 0 !== config.key && (key = "" + config.key), config)
          hasOwnProperty.call(config, propName) && "key" !== propName && "__self" !== propName && "__source" !== propName && (props[propName] = config[propName]);
      var childrenLength = arguments.length - 2;
      if (1 === childrenLength) props.children = children;
      else if (1 < childrenLength) {
        for (var childArray = Array(childrenLength), i = 0; i < childrenLength; i++)
          childArray[i] = arguments[i + 2];
        props.children = childArray;
      }
      if (type && type.defaultProps)
        for (propName in childrenLength = type.defaultProps, childrenLength)
          void 0 === props[propName] && (props[propName] = childrenLength[propName]);
      return ReactElement(type, key, props);
    };
    exports.createRef = function() {
      return { current: null };
    };
    exports.forwardRef = function(render) {
      return { $$typeof: REACT_FORWARD_REF_TYPE, render };
    };
    exports.isValidElement = isValidElement;
    exports.lazy = function(ctor) {
      return {
        $$typeof: REACT_LAZY_TYPE,
        _payload: { _status: -1, _result: ctor },
        _init: lazyInitializer
      };
    };
    exports.memo = function(type, compare) {
      return {
        $$typeof: REACT_MEMO_TYPE,
        type,
        compare: void 0 === compare ? null : compare
      };
    };
    exports.startTransition = function(scope) {
      var prevTransition = ReactSharedInternals.T, currentTransition = {};
      ReactSharedInternals.T = currentTransition;
      try {
        var returnValue = scope(), onStartTransitionFinish = ReactSharedInternals.S;
        null !== onStartTransitionFinish && onStartTransitionFinish(currentTransition, returnValue);
        "object" === typeof returnValue && null !== returnValue && "function" === typeof returnValue.then && returnValue.then(noop, reportGlobalError);
      } catch (error) {
        reportGlobalError(error);
      } finally {
        null !== prevTransition && null !== currentTransition.types && (prevTransition.types = currentTransition.types), ReactSharedInternals.T = prevTransition;
      }
    };
    exports.unstable_useCacheRefresh = function() {
      return ReactSharedInternals.H.useCacheRefresh();
    };
    exports.use = function(usable) {
      return ReactSharedInternals.H.use(usable);
    };
    exports.useActionState = function(action, initialState, permalink) {
      return ReactSharedInternals.H.useActionState(action, initialState, permalink);
    };
    exports.useCallback = function(callback, deps) {
      return ReactSharedInternals.H.useCallback(callback, deps);
    };
    exports.useContext = function(Context) {
      return ReactSharedInternals.H.useContext(Context);
    };
    exports.useDebugValue = function() {
    };
    exports.useDeferredValue = function(value, initialValue) {
      return ReactSharedInternals.H.useDeferredValue(value, initialValue);
    };
    exports.useEffect = function(create2, deps) {
      return ReactSharedInternals.H.useEffect(create2, deps);
    };
    exports.useEffectEvent = function(callback) {
      return ReactSharedInternals.H.useEffectEvent(callback);
    };
    exports.useId = function() {
      return ReactSharedInternals.H.useId();
    };
    exports.useImperativeHandle = function(ref, create2, deps) {
      return ReactSharedInternals.H.useImperativeHandle(ref, create2, deps);
    };
    exports.useInsertionEffect = function(create2, deps) {
      return ReactSharedInternals.H.useInsertionEffect(create2, deps);
    };
    exports.useLayoutEffect = function(create2, deps) {
      return ReactSharedInternals.H.useLayoutEffect(create2, deps);
    };
    exports.useMemo = function(create2, deps) {
      return ReactSharedInternals.H.useMemo(create2, deps);
    };
    exports.useOptimistic = function(passthrough, reducer) {
      return ReactSharedInternals.H.useOptimistic(passthrough, reducer);
    };
    exports.useReducer = function(reducer, initialArg, init) {
      return ReactSharedInternals.H.useReducer(reducer, initialArg, init);
    };
    exports.useRef = function(initialValue) {
      return ReactSharedInternals.H.useRef(initialValue);
    };
    exports.useState = function(initialState) {
      return ReactSharedInternals.H.useState(initialState);
    };
    exports.useSyncExternalStore = function(subscribe, getSnapshot, getServerSnapshot) {
      return ReactSharedInternals.H.useSyncExternalStore(
        subscribe,
        getSnapshot,
        getServerSnapshot
      );
    };
    exports.useTransition = function() {
      return ReactSharedInternals.H.useTransition();
    };
    exports.version = "19.2.8";
  }
});

// node_modules/react/cjs/react.development.js
var require_react_development = __commonJS({
  "node_modules/react/cjs/react.development.js"(exports, module) {
    "use strict";
    "production" !== process.env.NODE_ENV && (function() {
      function defineDeprecationWarning(methodName, info) {
        Object.defineProperty(Component.prototype, methodName, {
          get: function() {
            console.warn(
              "%s(...) is deprecated in plain JavaScript React classes. %s",
              info[0],
              info[1]
            );
          }
        });
      }
      function getIteratorFn(maybeIterable) {
        if (null === maybeIterable || "object" !== typeof maybeIterable)
          return null;
        maybeIterable = MAYBE_ITERATOR_SYMBOL && maybeIterable[MAYBE_ITERATOR_SYMBOL] || maybeIterable["@@iterator"];
        return "function" === typeof maybeIterable ? maybeIterable : null;
      }
      function warnNoop(publicInstance, callerName) {
        publicInstance = (publicInstance = publicInstance.constructor) && (publicInstance.displayName || publicInstance.name) || "ReactClass";
        var warningKey = publicInstance + "." + callerName;
        didWarnStateUpdateForUnmountedComponent[warningKey] || (console.error(
          "Can't call %s on a component that is not yet mounted. This is a no-op, but it might indicate a bug in your application. Instead, assign to `this.state` directly or define a `state = {};` class property with the desired state in the %s component.",
          callerName,
          publicInstance
        ), didWarnStateUpdateForUnmountedComponent[warningKey] = true);
      }
      function Component(props, context, updater) {
        this.props = props;
        this.context = context;
        this.refs = emptyObject;
        this.updater = updater || ReactNoopUpdateQueue;
      }
      function ComponentDummy() {
      }
      function PureComponent(props, context, updater) {
        this.props = props;
        this.context = context;
        this.refs = emptyObject;
        this.updater = updater || ReactNoopUpdateQueue;
      }
      function noop() {
      }
      function testStringCoercion(value) {
        return "" + value;
      }
      function checkKeyStringCoercion(value) {
        try {
          testStringCoercion(value);
          var JSCompiler_inline_result = false;
        } catch (e) {
          JSCompiler_inline_result = true;
        }
        if (JSCompiler_inline_result) {
          JSCompiler_inline_result = console;
          var JSCompiler_temp_const = JSCompiler_inline_result.error;
          var JSCompiler_inline_result$jscomp$0 = "function" === typeof Symbol && Symbol.toStringTag && value[Symbol.toStringTag] || value.constructor.name || "Object";
          JSCompiler_temp_const.call(
            JSCompiler_inline_result,
            "The provided key is an unsupported type %s. This value must be coerced to a string before using it here.",
            JSCompiler_inline_result$jscomp$0
          );
          return testStringCoercion(value);
        }
      }
      function getComponentNameFromType(type) {
        if (null == type) return null;
        if ("function" === typeof type)
          return type.$$typeof === REACT_CLIENT_REFERENCE ? null : type.displayName || type.name || null;
        if ("string" === typeof type) return type;
        switch (type) {
          case REACT_FRAGMENT_TYPE:
            return "Fragment";
          case REACT_PROFILER_TYPE:
            return "Profiler";
          case REACT_STRICT_MODE_TYPE:
            return "StrictMode";
          case REACT_SUSPENSE_TYPE:
            return "Suspense";
          case REACT_SUSPENSE_LIST_TYPE:
            return "SuspenseList";
          case REACT_ACTIVITY_TYPE:
            return "Activity";
        }
        if ("object" === typeof type)
          switch ("number" === typeof type.tag && console.error(
            "Received an unexpected object in getComponentNameFromType(). This is likely a bug in React. Please file an issue."
          ), type.$$typeof) {
            case REACT_PORTAL_TYPE:
              return "Portal";
            case REACT_CONTEXT_TYPE:
              return type.displayName || "Context";
            case REACT_CONSUMER_TYPE:
              return (type._context.displayName || "Context") + ".Consumer";
            case REACT_FORWARD_REF_TYPE:
              var innerType = type.render;
              type = type.displayName;
              type || (type = innerType.displayName || innerType.name || "", type = "" !== type ? "ForwardRef(" + type + ")" : "ForwardRef");
              return type;
            case REACT_MEMO_TYPE:
              return innerType = type.displayName || null, null !== innerType ? innerType : getComponentNameFromType(type.type) || "Memo";
            case REACT_LAZY_TYPE:
              innerType = type._payload;
              type = type._init;
              try {
                return getComponentNameFromType(type(innerType));
              } catch (x) {
              }
          }
        return null;
      }
      function getTaskName(type) {
        if (type === REACT_FRAGMENT_TYPE) return "<>";
        if ("object" === typeof type && null !== type && type.$$typeof === REACT_LAZY_TYPE)
          return "<...>";
        try {
          var name = getComponentNameFromType(type);
          return name ? "<" + name + ">" : "<...>";
        } catch (x) {
          return "<...>";
        }
      }
      function getOwner() {
        var dispatcher = ReactSharedInternals.A;
        return null === dispatcher ? null : dispatcher.getOwner();
      }
      function UnknownOwner() {
        return Error("react-stack-top-frame");
      }
      function hasValidKey(config) {
        if (hasOwnProperty.call(config, "key")) {
          var getter = Object.getOwnPropertyDescriptor(config, "key").get;
          if (getter && getter.isReactWarning) return false;
        }
        return void 0 !== config.key;
      }
      function defineKeyPropWarningGetter(props, displayName) {
        function warnAboutAccessingKey() {
          specialPropKeyWarningShown || (specialPropKeyWarningShown = true, console.error(
            "%s: `key` is not a prop. Trying to access it will result in `undefined` being returned. If you need to access the same value within the child component, you should pass it as a different prop. (https://react.dev/link/special-props)",
            displayName
          ));
        }
        warnAboutAccessingKey.isReactWarning = true;
        Object.defineProperty(props, "key", {
          get: warnAboutAccessingKey,
          configurable: true
        });
      }
      function elementRefGetterWithDeprecationWarning() {
        var componentName = getComponentNameFromType(this.type);
        didWarnAboutElementRef[componentName] || (didWarnAboutElementRef[componentName] = true, console.error(
          "Accessing element.ref was removed in React 19. ref is now a regular prop. It will be removed from the JSX Element type in a future release."
        ));
        componentName = this.props.ref;
        return void 0 !== componentName ? componentName : null;
      }
      function ReactElement(type, key, props, owner, debugStack, debugTask) {
        var refProp = props.ref;
        type = {
          $$typeof: REACT_ELEMENT_TYPE,
          type,
          key,
          props,
          _owner: owner
        };
        null !== (void 0 !== refProp ? refProp : null) ? Object.defineProperty(type, "ref", {
          enumerable: false,
          get: elementRefGetterWithDeprecationWarning
        }) : Object.defineProperty(type, "ref", { enumerable: false, value: null });
        type._store = {};
        Object.defineProperty(type._store, "validated", {
          configurable: false,
          enumerable: false,
          writable: true,
          value: 0
        });
        Object.defineProperty(type, "_debugInfo", {
          configurable: false,
          enumerable: false,
          writable: true,
          value: null
        });
        Object.defineProperty(type, "_debugStack", {
          configurable: false,
          enumerable: false,
          writable: true,
          value: debugStack
        });
        Object.defineProperty(type, "_debugTask", {
          configurable: false,
          enumerable: false,
          writable: true,
          value: debugTask
        });
        Object.freeze && (Object.freeze(type.props), Object.freeze(type));
        return type;
      }
      function cloneAndReplaceKey(oldElement, newKey) {
        newKey = ReactElement(
          oldElement.type,
          newKey,
          oldElement.props,
          oldElement._owner,
          oldElement._debugStack,
          oldElement._debugTask
        );
        oldElement._store && (newKey._store.validated = oldElement._store.validated);
        return newKey;
      }
      function validateChildKeys(node) {
        isValidElement(node) ? node._store && (node._store.validated = 1) : "object" === typeof node && null !== node && node.$$typeof === REACT_LAZY_TYPE && ("fulfilled" === node._payload.status ? isValidElement(node._payload.value) && node._payload.value._store && (node._payload.value._store.validated = 1) : node._store && (node._store.validated = 1));
      }
      function isValidElement(object) {
        return "object" === typeof object && null !== object && object.$$typeof === REACT_ELEMENT_TYPE;
      }
      function escape(key) {
        var escaperLookup = { "=": "=0", ":": "=2" };
        return "$" + key.replace(/[=:]/g, function(match) {
          return escaperLookup[match];
        });
      }
      function getElementKey(element, index) {
        return "object" === typeof element && null !== element && null != element.key ? (checkKeyStringCoercion(element.key), escape("" + element.key)) : index.toString(36);
      }
      function resolveThenable(thenable) {
        switch (thenable.status) {
          case "fulfilled":
            return thenable.value;
          case "rejected":
            throw thenable.reason;
          default:
            switch ("string" === typeof thenable.status ? thenable.then(noop, noop) : (thenable.status = "pending", thenable.then(
              function(fulfilledValue) {
                "pending" === thenable.status && (thenable.status = "fulfilled", thenable.value = fulfilledValue);
              },
              function(error) {
                "pending" === thenable.status && (thenable.status = "rejected", thenable.reason = error);
              }
            )), thenable.status) {
              case "fulfilled":
                return thenable.value;
              case "rejected":
                throw thenable.reason;
            }
        }
        throw thenable;
      }
      function mapIntoArray(children, array, escapedPrefix, nameSoFar, callback) {
        var type = typeof children;
        if ("undefined" === type || "boolean" === type) children = null;
        var invokeCallback = false;
        if (null === children) invokeCallback = true;
        else
          switch (type) {
            case "bigint":
            case "string":
            case "number":
              invokeCallback = true;
              break;
            case "object":
              switch (children.$$typeof) {
                case REACT_ELEMENT_TYPE:
                case REACT_PORTAL_TYPE:
                  invokeCallback = true;
                  break;
                case REACT_LAZY_TYPE:
                  return invokeCallback = children._init, mapIntoArray(
                    invokeCallback(children._payload),
                    array,
                    escapedPrefix,
                    nameSoFar,
                    callback
                  );
              }
          }
        if (invokeCallback) {
          invokeCallback = children;
          callback = callback(invokeCallback);
          var childKey = "" === nameSoFar ? "." + getElementKey(invokeCallback, 0) : nameSoFar;
          isArrayImpl(callback) ? (escapedPrefix = "", null != childKey && (escapedPrefix = childKey.replace(userProvidedKeyEscapeRegex, "$&/") + "/"), mapIntoArray(callback, array, escapedPrefix, "", function(c) {
            return c;
          })) : null != callback && (isValidElement(callback) && (null != callback.key && (invokeCallback && invokeCallback.key === callback.key || checkKeyStringCoercion(callback.key)), escapedPrefix = cloneAndReplaceKey(
            callback,
            escapedPrefix + (null == callback.key || invokeCallback && invokeCallback.key === callback.key ? "" : ("" + callback.key).replace(
              userProvidedKeyEscapeRegex,
              "$&/"
            ) + "/") + childKey
          ), "" !== nameSoFar && null != invokeCallback && isValidElement(invokeCallback) && null == invokeCallback.key && invokeCallback._store && !invokeCallback._store.validated && (escapedPrefix._store.validated = 2), callback = escapedPrefix), array.push(callback));
          return 1;
        }
        invokeCallback = 0;
        childKey = "" === nameSoFar ? "." : nameSoFar + ":";
        if (isArrayImpl(children))
          for (var i = 0; i < children.length; i++)
            nameSoFar = children[i], type = childKey + getElementKey(nameSoFar, i), invokeCallback += mapIntoArray(
              nameSoFar,
              array,
              escapedPrefix,
              type,
              callback
            );
        else if (i = getIteratorFn(children), "function" === typeof i)
          for (i === children.entries && (didWarnAboutMaps || console.warn(
            "Using Maps as children is not supported. Use an array of keyed ReactElements instead."
          ), didWarnAboutMaps = true), children = i.call(children), i = 0; !(nameSoFar = children.next()).done; )
            nameSoFar = nameSoFar.value, type = childKey + getElementKey(nameSoFar, i++), invokeCallback += mapIntoArray(
              nameSoFar,
              array,
              escapedPrefix,
              type,
              callback
            );
        else if ("object" === type) {
          if ("function" === typeof children.then)
            return mapIntoArray(
              resolveThenable(children),
              array,
              escapedPrefix,
              nameSoFar,
              callback
            );
          array = String(children);
          throw Error(
            "Objects are not valid as a React child (found: " + ("[object Object]" === array ? "object with keys {" + Object.keys(children).join(", ") + "}" : array) + "). If you meant to render a collection of children, use an array instead."
          );
        }
        return invokeCallback;
      }
      function mapChildren(children, func, context) {
        if (null == children) return children;
        var result = [], count = 0;
        mapIntoArray(children, result, "", "", function(child) {
          return func.call(context, child, count++);
        });
        return result;
      }
      function lazyInitializer(payload) {
        if (-1 === payload._status) {
          var ioInfo = payload._ioInfo;
          null != ioInfo && (ioInfo.start = ioInfo.end = performance.now());
          ioInfo = payload._result;
          var thenable = ioInfo();
          thenable.then(
            function(moduleObject) {
              if (0 === payload._status || -1 === payload._status) {
                payload._status = 1;
                payload._result = moduleObject;
                var _ioInfo = payload._ioInfo;
                null != _ioInfo && (_ioInfo.end = performance.now());
                void 0 === thenable.status && (thenable.status = "fulfilled", thenable.value = moduleObject);
              }
            },
            function(error) {
              if (0 === payload._status || -1 === payload._status) {
                payload._status = 2;
                payload._result = error;
                var _ioInfo2 = payload._ioInfo;
                null != _ioInfo2 && (_ioInfo2.end = performance.now());
                void 0 === thenable.status && (thenable.status = "rejected", thenable.reason = error);
              }
            }
          );
          ioInfo = payload._ioInfo;
          if (null != ioInfo) {
            ioInfo.value = thenable;
            var displayName = thenable.displayName;
            "string" === typeof displayName && (ioInfo.name = displayName);
          }
          -1 === payload._status && (payload._status = 0, payload._result = thenable);
        }
        if (1 === payload._status)
          return ioInfo = payload._result, void 0 === ioInfo && console.error(
            "lazy: Expected the result of a dynamic import() call. Instead received: %s\n\nYour code should look like: \n  const MyComponent = lazy(() => import('./MyComponent'))\n\nDid you accidentally put curly braces around the import?",
            ioInfo
          ), "default" in ioInfo || console.error(
            "lazy: Expected the result of a dynamic import() call. Instead received: %s\n\nYour code should look like: \n  const MyComponent = lazy(() => import('./MyComponent'))",
            ioInfo
          ), ioInfo.default;
        throw payload._result;
      }
      function resolveDispatcher() {
        var dispatcher = ReactSharedInternals.H;
        null === dispatcher && console.error(
          "Invalid hook call. Hooks can only be called inside of the body of a function component. This could happen for one of the following reasons:\n1. You might have mismatching versions of React and the renderer (such as React DOM)\n2. You might be breaking the Rules of Hooks\n3. You might have more than one copy of React in the same app\nSee https://react.dev/link/invalid-hook-call for tips about how to debug and fix this problem."
        );
        return dispatcher;
      }
      function releaseAsyncTransition() {
        ReactSharedInternals.asyncTransitions--;
      }
      function enqueueTask(task) {
        if (null === enqueueTaskImpl)
          try {
            var requireString = ("require" + Math.random()).slice(0, 7);
            enqueueTaskImpl = (module && module[requireString]).call(
              module,
              "timers"
            ).setImmediate;
          } catch (_err) {
            enqueueTaskImpl = function(callback) {
              false === didWarnAboutMessageChannel && (didWarnAboutMessageChannel = true, "undefined" === typeof MessageChannel && console.error(
                "This browser does not have a MessageChannel implementation, so enqueuing tasks via await act(async () => ...) will fail. Please file an issue at https://github.com/facebook/react/issues if you encounter this warning."
              ));
              var channel = new MessageChannel();
              channel.port1.onmessage = callback;
              channel.port2.postMessage(void 0);
            };
          }
        return enqueueTaskImpl(task);
      }
      function aggregateErrors(errors) {
        return 1 < errors.length && "function" === typeof AggregateError ? new AggregateError(errors) : errors[0];
      }
      function popActScope(prevActQueue, prevActScopeDepth) {
        prevActScopeDepth !== actScopeDepth - 1 && console.error(
          "You seem to have overlapping act() calls, this is not supported. Be sure to await previous act() calls before making a new one. "
        );
        actScopeDepth = prevActScopeDepth;
      }
      function recursivelyFlushAsyncActWork(returnValue, resolve, reject) {
        var queue = ReactSharedInternals.actQueue;
        if (null !== queue)
          if (0 !== queue.length)
            try {
              flushActQueue(queue);
              enqueueTask(function() {
                return recursivelyFlushAsyncActWork(returnValue, resolve, reject);
              });
              return;
            } catch (error) {
              ReactSharedInternals.thrownErrors.push(error);
            }
          else ReactSharedInternals.actQueue = null;
        0 < ReactSharedInternals.thrownErrors.length ? (queue = aggregateErrors(ReactSharedInternals.thrownErrors), ReactSharedInternals.thrownErrors.length = 0, reject(queue)) : resolve(returnValue);
      }
      function flushActQueue(queue) {
        if (!isFlushing) {
          isFlushing = true;
          var i = 0;
          try {
            for (; i < queue.length; i++) {
              var callback = queue[i];
              do {
                ReactSharedInternals.didUsePromise = false;
                var continuation = callback(false);
                if (null !== continuation) {
                  if (ReactSharedInternals.didUsePromise) {
                    queue[i] = callback;
                    queue.splice(0, i);
                    return;
                  }
                  callback = continuation;
                } else break;
              } while (1);
            }
            queue.length = 0;
          } catch (error) {
            queue.splice(0, i + 1), ReactSharedInternals.thrownErrors.push(error);
          } finally {
            isFlushing = false;
          }
        }
      }
      "undefined" !== typeof __REACT_DEVTOOLS_GLOBAL_HOOK__ && "function" === typeof __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStart && __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStart(Error());
      var REACT_ELEMENT_TYPE = /* @__PURE__ */ Symbol.for("react.transitional.element"), REACT_PORTAL_TYPE = /* @__PURE__ */ Symbol.for("react.portal"), REACT_FRAGMENT_TYPE = /* @__PURE__ */ Symbol.for("react.fragment"), REACT_STRICT_MODE_TYPE = /* @__PURE__ */ Symbol.for("react.strict_mode"), REACT_PROFILER_TYPE = /* @__PURE__ */ Symbol.for("react.profiler"), REACT_CONSUMER_TYPE = /* @__PURE__ */ Symbol.for("react.consumer"), REACT_CONTEXT_TYPE = /* @__PURE__ */ Symbol.for("react.context"), REACT_FORWARD_REF_TYPE = /* @__PURE__ */ Symbol.for("react.forward_ref"), REACT_SUSPENSE_TYPE = /* @__PURE__ */ Symbol.for("react.suspense"), REACT_SUSPENSE_LIST_TYPE = /* @__PURE__ */ Symbol.for("react.suspense_list"), REACT_MEMO_TYPE = /* @__PURE__ */ Symbol.for("react.memo"), REACT_LAZY_TYPE = /* @__PURE__ */ Symbol.for("react.lazy"), REACT_ACTIVITY_TYPE = /* @__PURE__ */ Symbol.for("react.activity"), MAYBE_ITERATOR_SYMBOL = Symbol.iterator, didWarnStateUpdateForUnmountedComponent = {}, ReactNoopUpdateQueue = {
        isMounted: function() {
          return false;
        },
        enqueueForceUpdate: function(publicInstance) {
          warnNoop(publicInstance, "forceUpdate");
        },
        enqueueReplaceState: function(publicInstance) {
          warnNoop(publicInstance, "replaceState");
        },
        enqueueSetState: function(publicInstance) {
          warnNoop(publicInstance, "setState");
        }
      }, assign = Object.assign, emptyObject = {};
      Object.freeze(emptyObject);
      Component.prototype.isReactComponent = {};
      Component.prototype.setState = function(partialState, callback) {
        if ("object" !== typeof partialState && "function" !== typeof partialState && null != partialState)
          throw Error(
            "takes an object of state variables to update or a function which returns an object of state variables."
          );
        this.updater.enqueueSetState(this, partialState, callback, "setState");
      };
      Component.prototype.forceUpdate = function(callback) {
        this.updater.enqueueForceUpdate(this, callback, "forceUpdate");
      };
      var deprecatedAPIs = {
        isMounted: [
          "isMounted",
          "Instead, make sure to clean up subscriptions and pending requests in componentWillUnmount to prevent memory leaks."
        ],
        replaceState: [
          "replaceState",
          "Refactor your code to use setState instead (see https://github.com/facebook/react/issues/3236)."
        ]
      };
      for (fnName in deprecatedAPIs)
        deprecatedAPIs.hasOwnProperty(fnName) && defineDeprecationWarning(fnName, deprecatedAPIs[fnName]);
      ComponentDummy.prototype = Component.prototype;
      deprecatedAPIs = PureComponent.prototype = new ComponentDummy();
      deprecatedAPIs.constructor = PureComponent;
      assign(deprecatedAPIs, Component.prototype);
      deprecatedAPIs.isPureReactComponent = true;
      var isArrayImpl = Array.isArray, REACT_CLIENT_REFERENCE = /* @__PURE__ */ Symbol.for("react.client.reference"), ReactSharedInternals = {
        H: null,
        A: null,
        T: null,
        S: null,
        actQueue: null,
        asyncTransitions: 0,
        isBatchingLegacy: false,
        didScheduleLegacyUpdate: false,
        didUsePromise: false,
        thrownErrors: [],
        getCurrentStack: null,
        recentlyCreatedOwnerStacks: 0
      }, hasOwnProperty = Object.prototype.hasOwnProperty, createTask = console.createTask ? console.createTask : function() {
        return null;
      };
      deprecatedAPIs = {
        react_stack_bottom_frame: function(callStackForError) {
          return callStackForError();
        }
      };
      var specialPropKeyWarningShown, didWarnAboutOldJSXRuntime;
      var didWarnAboutElementRef = {};
      var unknownOwnerDebugStack = deprecatedAPIs.react_stack_bottom_frame.bind(
        deprecatedAPIs,
        UnknownOwner
      )();
      var unknownOwnerDebugTask = createTask(getTaskName(UnknownOwner));
      var didWarnAboutMaps = false, userProvidedKeyEscapeRegex = /\/+/g, reportGlobalError = "function" === typeof reportError ? reportError : function(error) {
        if ("object" === typeof window && "function" === typeof window.ErrorEvent) {
          var event = new window.ErrorEvent("error", {
            bubbles: true,
            cancelable: true,
            message: "object" === typeof error && null !== error && "string" === typeof error.message ? String(error.message) : String(error),
            error
          });
          if (!window.dispatchEvent(event)) return;
        } else if ("object" === typeof process && "function" === typeof process.emit) {
          process.emit("uncaughtException", error);
          return;
        }
        console.error(error);
      }, didWarnAboutMessageChannel = false, enqueueTaskImpl = null, actScopeDepth = 0, didWarnNoAwaitAct = false, isFlushing = false, queueSeveralMicrotasks = "function" === typeof queueMicrotask ? function(callback) {
        queueMicrotask(function() {
          return queueMicrotask(callback);
        });
      } : enqueueTask;
      deprecatedAPIs = Object.freeze({
        __proto__: null,
        c: function(size) {
          return resolveDispatcher().useMemoCache(size);
        }
      });
      var fnName = {
        map: mapChildren,
        forEach: function(children, forEachFunc, forEachContext) {
          mapChildren(
            children,
            function() {
              forEachFunc.apply(this, arguments);
            },
            forEachContext
          );
        },
        count: function(children) {
          var n = 0;
          mapChildren(children, function() {
            n++;
          });
          return n;
        },
        toArray: function(children) {
          return mapChildren(children, function(child) {
            return child;
          }) || [];
        },
        only: function(children) {
          if (!isValidElement(children))
            throw Error(
              "React.Children.only expected to receive a single React element child."
            );
          return children;
        }
      };
      exports.Activity = REACT_ACTIVITY_TYPE;
      exports.Children = fnName;
      exports.Component = Component;
      exports.Fragment = REACT_FRAGMENT_TYPE;
      exports.Profiler = REACT_PROFILER_TYPE;
      exports.PureComponent = PureComponent;
      exports.StrictMode = REACT_STRICT_MODE_TYPE;
      exports.Suspense = REACT_SUSPENSE_TYPE;
      exports.__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE = ReactSharedInternals;
      exports.__COMPILER_RUNTIME = deprecatedAPIs;
      exports.act = function(callback) {
        var prevActQueue = ReactSharedInternals.actQueue, prevActScopeDepth = actScopeDepth;
        actScopeDepth++;
        var queue = ReactSharedInternals.actQueue = null !== prevActQueue ? prevActQueue : [], didAwaitActCall = false;
        try {
          var result = callback();
        } catch (error) {
          ReactSharedInternals.thrownErrors.push(error);
        }
        if (0 < ReactSharedInternals.thrownErrors.length)
          throw popActScope(prevActQueue, prevActScopeDepth), callback = aggregateErrors(ReactSharedInternals.thrownErrors), ReactSharedInternals.thrownErrors.length = 0, callback;
        if (null !== result && "object" === typeof result && "function" === typeof result.then) {
          var thenable = result;
          queueSeveralMicrotasks(function() {
            didAwaitActCall || didWarnNoAwaitAct || (didWarnNoAwaitAct = true, console.error(
              "You called act(async () => ...) without await. This could lead to unexpected testing behaviour, interleaving multiple act calls and mixing their scopes. You should - await act(async () => ...);"
            ));
          });
          return {
            then: function(resolve, reject) {
              didAwaitActCall = true;
              thenable.then(
                function(returnValue) {
                  popActScope(prevActQueue, prevActScopeDepth);
                  if (0 === prevActScopeDepth) {
                    try {
                      flushActQueue(queue), enqueueTask(function() {
                        return recursivelyFlushAsyncActWork(
                          returnValue,
                          resolve,
                          reject
                        );
                      });
                    } catch (error$0) {
                      ReactSharedInternals.thrownErrors.push(error$0);
                    }
                    if (0 < ReactSharedInternals.thrownErrors.length) {
                      var _thrownError = aggregateErrors(
                        ReactSharedInternals.thrownErrors
                      );
                      ReactSharedInternals.thrownErrors.length = 0;
                      reject(_thrownError);
                    }
                  } else resolve(returnValue);
                },
                function(error) {
                  popActScope(prevActQueue, prevActScopeDepth);
                  0 < ReactSharedInternals.thrownErrors.length ? (error = aggregateErrors(
                    ReactSharedInternals.thrownErrors
                  ), ReactSharedInternals.thrownErrors.length = 0, reject(error)) : reject(error);
                }
              );
            }
          };
        }
        var returnValue$jscomp$0 = result;
        popActScope(prevActQueue, prevActScopeDepth);
        0 === prevActScopeDepth && (flushActQueue(queue), 0 !== queue.length && queueSeveralMicrotasks(function() {
          didAwaitActCall || didWarnNoAwaitAct || (didWarnNoAwaitAct = true, console.error(
            "A component suspended inside an `act` scope, but the `act` call was not awaited. When testing React components that depend on asynchronous data, you must await the result:\n\nawait act(() => ...)"
          ));
        }), ReactSharedInternals.actQueue = null);
        if (0 < ReactSharedInternals.thrownErrors.length)
          throw callback = aggregateErrors(ReactSharedInternals.thrownErrors), ReactSharedInternals.thrownErrors.length = 0, callback;
        return {
          then: function(resolve, reject) {
            didAwaitActCall = true;
            0 === prevActScopeDepth ? (ReactSharedInternals.actQueue = queue, enqueueTask(function() {
              return recursivelyFlushAsyncActWork(
                returnValue$jscomp$0,
                resolve,
                reject
              );
            })) : resolve(returnValue$jscomp$0);
          }
        };
      };
      exports.cache = function(fn) {
        return function() {
          return fn.apply(null, arguments);
        };
      };
      exports.cacheSignal = function() {
        return null;
      };
      exports.captureOwnerStack = function() {
        var getCurrentStack = ReactSharedInternals.getCurrentStack;
        return null === getCurrentStack ? null : getCurrentStack();
      };
      exports.cloneElement = function(element, config, children) {
        if (null === element || void 0 === element)
          throw Error(
            "The argument must be a React element, but you passed " + element + "."
          );
        var props = assign({}, element.props), key = element.key, owner = element._owner;
        if (null != config) {
          var JSCompiler_inline_result;
          a: {
            if (hasOwnProperty.call(config, "ref") && (JSCompiler_inline_result = Object.getOwnPropertyDescriptor(
              config,
              "ref"
            ).get) && JSCompiler_inline_result.isReactWarning) {
              JSCompiler_inline_result = false;
              break a;
            }
            JSCompiler_inline_result = void 0 !== config.ref;
          }
          JSCompiler_inline_result && (owner = getOwner());
          hasValidKey(config) && (checkKeyStringCoercion(config.key), key = "" + config.key);
          for (propName in config)
            !hasOwnProperty.call(config, propName) || "key" === propName || "__self" === propName || "__source" === propName || "ref" === propName && void 0 === config.ref || (props[propName] = config[propName]);
        }
        var propName = arguments.length - 2;
        if (1 === propName) props.children = children;
        else if (1 < propName) {
          JSCompiler_inline_result = Array(propName);
          for (var i = 0; i < propName; i++)
            JSCompiler_inline_result[i] = arguments[i + 2];
          props.children = JSCompiler_inline_result;
        }
        props = ReactElement(
          element.type,
          key,
          props,
          owner,
          element._debugStack,
          element._debugTask
        );
        for (key = 2; key < arguments.length; key++)
          validateChildKeys(arguments[key]);
        return props;
      };
      exports.createContext = function(defaultValue) {
        defaultValue = {
          $$typeof: REACT_CONTEXT_TYPE,
          _currentValue: defaultValue,
          _currentValue2: defaultValue,
          _threadCount: 0,
          Provider: null,
          Consumer: null
        };
        defaultValue.Provider = defaultValue;
        defaultValue.Consumer = {
          $$typeof: REACT_CONSUMER_TYPE,
          _context: defaultValue
        };
        defaultValue._currentRenderer = null;
        defaultValue._currentRenderer2 = null;
        return defaultValue;
      };
      exports.createElement = function(type, config, children) {
        for (var i = 2; i < arguments.length; i++)
          validateChildKeys(arguments[i]);
        i = {};
        var key = null;
        if (null != config)
          for (propName in didWarnAboutOldJSXRuntime || !("__self" in config) || "key" in config || (didWarnAboutOldJSXRuntime = true, console.warn(
            "Your app (or one of its dependencies) is using an outdated JSX transform. Update to the modern JSX transform for faster performance: https://react.dev/link/new-jsx-transform"
          )), hasValidKey(config) && (checkKeyStringCoercion(config.key), key = "" + config.key), config)
            hasOwnProperty.call(config, propName) && "key" !== propName && "__self" !== propName && "__source" !== propName && (i[propName] = config[propName]);
        var childrenLength = arguments.length - 2;
        if (1 === childrenLength) i.children = children;
        else if (1 < childrenLength) {
          for (var childArray = Array(childrenLength), _i = 0; _i < childrenLength; _i++)
            childArray[_i] = arguments[_i + 2];
          Object.freeze && Object.freeze(childArray);
          i.children = childArray;
        }
        if (type && type.defaultProps)
          for (propName in childrenLength = type.defaultProps, childrenLength)
            void 0 === i[propName] && (i[propName] = childrenLength[propName]);
        key && defineKeyPropWarningGetter(
          i,
          "function" === typeof type ? type.displayName || type.name || "Unknown" : type
        );
        var propName = 1e4 > ReactSharedInternals.recentlyCreatedOwnerStacks++;
        return ReactElement(
          type,
          key,
          i,
          getOwner(),
          propName ? Error("react-stack-top-frame") : unknownOwnerDebugStack,
          propName ? createTask(getTaskName(type)) : unknownOwnerDebugTask
        );
      };
      exports.createRef = function() {
        var refObject = { current: null };
        Object.seal(refObject);
        return refObject;
      };
      exports.forwardRef = function(render) {
        null != render && render.$$typeof === REACT_MEMO_TYPE ? console.error(
          "forwardRef requires a render function but received a `memo` component. Instead of forwardRef(memo(...)), use memo(forwardRef(...))."
        ) : "function" !== typeof render ? console.error(
          "forwardRef requires a render function but was given %s.",
          null === render ? "null" : typeof render
        ) : 0 !== render.length && 2 !== render.length && console.error(
          "forwardRef render functions accept exactly two parameters: props and ref. %s",
          1 === render.length ? "Did you forget to use the ref parameter?" : "Any additional parameter will be undefined."
        );
        null != render && null != render.defaultProps && console.error(
          "forwardRef render functions do not support defaultProps. Did you accidentally pass a React component?"
        );
        var elementType = { $$typeof: REACT_FORWARD_REF_TYPE, render }, ownName;
        Object.defineProperty(elementType, "displayName", {
          enumerable: false,
          configurable: true,
          get: function() {
            return ownName;
          },
          set: function(name) {
            ownName = name;
            render.name || render.displayName || (Object.defineProperty(render, "name", { value: name }), render.displayName = name);
          }
        });
        return elementType;
      };
      exports.isValidElement = isValidElement;
      exports.lazy = function(ctor) {
        ctor = { _status: -1, _result: ctor };
        var lazyType = {
          $$typeof: REACT_LAZY_TYPE,
          _payload: ctor,
          _init: lazyInitializer
        }, ioInfo = {
          name: "lazy",
          start: -1,
          end: -1,
          value: null,
          owner: null,
          debugStack: Error("react-stack-top-frame"),
          debugTask: console.createTask ? console.createTask("lazy()") : null
        };
        ctor._ioInfo = ioInfo;
        lazyType._debugInfo = [{ awaited: ioInfo }];
        return lazyType;
      };
      exports.memo = function(type, compare) {
        null == type && console.error(
          "memo: The first argument must be a component. Instead received: %s",
          null === type ? "null" : typeof type
        );
        compare = {
          $$typeof: REACT_MEMO_TYPE,
          type,
          compare: void 0 === compare ? null : compare
        };
        var ownName;
        Object.defineProperty(compare, "displayName", {
          enumerable: false,
          configurable: true,
          get: function() {
            return ownName;
          },
          set: function(name) {
            ownName = name;
            type.name || type.displayName || (Object.defineProperty(type, "name", { value: name }), type.displayName = name);
          }
        });
        return compare;
      };
      exports.startTransition = function(scope) {
        var prevTransition = ReactSharedInternals.T, currentTransition = {};
        currentTransition._updatedFibers = /* @__PURE__ */ new Set();
        ReactSharedInternals.T = currentTransition;
        try {
          var returnValue = scope(), onStartTransitionFinish = ReactSharedInternals.S;
          null !== onStartTransitionFinish && onStartTransitionFinish(currentTransition, returnValue);
          "object" === typeof returnValue && null !== returnValue && "function" === typeof returnValue.then && (ReactSharedInternals.asyncTransitions++, returnValue.then(releaseAsyncTransition, releaseAsyncTransition), returnValue.then(noop, reportGlobalError));
        } catch (error) {
          reportGlobalError(error);
        } finally {
          null === prevTransition && currentTransition._updatedFibers && (scope = currentTransition._updatedFibers.size, currentTransition._updatedFibers.clear(), 10 < scope && console.warn(
            "Detected a large number of updates inside startTransition. If this is due to a subscription please re-write it to use React provided hooks. Otherwise concurrent mode guarantees are off the table."
          )), null !== prevTransition && null !== currentTransition.types && (null !== prevTransition.types && prevTransition.types !== currentTransition.types && console.error(
            "We expected inner Transitions to have transferred the outer types set and that you cannot add to the outer Transition while inside the inner.This is a bug in React."
          ), prevTransition.types = currentTransition.types), ReactSharedInternals.T = prevTransition;
        }
      };
      exports.unstable_useCacheRefresh = function() {
        return resolveDispatcher().useCacheRefresh();
      };
      exports.use = function(usable) {
        return resolveDispatcher().use(usable);
      };
      exports.useActionState = function(action, initialState, permalink) {
        return resolveDispatcher().useActionState(
          action,
          initialState,
          permalink
        );
      };
      exports.useCallback = function(callback, deps) {
        return resolveDispatcher().useCallback(callback, deps);
      };
      exports.useContext = function(Context) {
        var dispatcher = resolveDispatcher();
        Context.$$typeof === REACT_CONSUMER_TYPE && console.error(
          "Calling useContext(Context.Consumer) is not supported and will cause bugs. Did you mean to call useContext(Context) instead?"
        );
        return dispatcher.useContext(Context);
      };
      exports.useDebugValue = function(value, formatterFn) {
        return resolveDispatcher().useDebugValue(value, formatterFn);
      };
      exports.useDeferredValue = function(value, initialValue) {
        return resolveDispatcher().useDeferredValue(value, initialValue);
      };
      exports.useEffect = function(create2, deps) {
        null == create2 && console.warn(
          "React Hook useEffect requires an effect callback. Did you forget to pass a callback to the hook?"
        );
        return resolveDispatcher().useEffect(create2, deps);
      };
      exports.useEffectEvent = function(callback) {
        return resolveDispatcher().useEffectEvent(callback);
      };
      exports.useId = function() {
        return resolveDispatcher().useId();
      };
      exports.useImperativeHandle = function(ref, create2, deps) {
        return resolveDispatcher().useImperativeHandle(ref, create2, deps);
      };
      exports.useInsertionEffect = function(create2, deps) {
        null == create2 && console.warn(
          "React Hook useInsertionEffect requires an effect callback. Did you forget to pass a callback to the hook?"
        );
        return resolveDispatcher().useInsertionEffect(create2, deps);
      };
      exports.useLayoutEffect = function(create2, deps) {
        null == create2 && console.warn(
          "React Hook useLayoutEffect requires an effect callback. Did you forget to pass a callback to the hook?"
        );
        return resolveDispatcher().useLayoutEffect(create2, deps);
      };
      exports.useMemo = function(create2, deps) {
        return resolveDispatcher().useMemo(create2, deps);
      };
      exports.useOptimistic = function(passthrough, reducer) {
        return resolveDispatcher().useOptimistic(passthrough, reducer);
      };
      exports.useReducer = function(reducer, initialArg, init) {
        return resolveDispatcher().useReducer(reducer, initialArg, init);
      };
      exports.useRef = function(initialValue) {
        return resolveDispatcher().useRef(initialValue);
      };
      exports.useState = function(initialState) {
        return resolveDispatcher().useState(initialState);
      };
      exports.useSyncExternalStore = function(subscribe, getSnapshot, getServerSnapshot) {
        return resolveDispatcher().useSyncExternalStore(
          subscribe,
          getSnapshot,
          getServerSnapshot
        );
      };
      exports.useTransition = function() {
        return resolveDispatcher().useTransition();
      };
      exports.version = "19.2.8";
      "undefined" !== typeof __REACT_DEVTOOLS_GLOBAL_HOOK__ && "function" === typeof __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStop && __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStop(Error());
    })();
  }
});

// node_modules/react/index.js
var require_react = __commonJS({
  "node_modules/react/index.js"(exports, module) {
    "use strict";
    if (process.env.NODE_ENV === "production") {
      module.exports = require_react_production();
    } else {
      module.exports = require_react_development();
    }
  }
});

// node_modules/use-sync-external-store/cjs/use-sync-external-store-shim.production.js
var require_use_sync_external_store_shim_production = __commonJS({
  "node_modules/use-sync-external-store/cjs/use-sync-external-store-shim.production.js"(exports) {
    "use strict";
    var React = require_react();
    function is(x, y) {
      return x === y && (0 !== x || 1 / x === 1 / y) || x !== x && y !== y;
    }
    var objectIs = "function" === typeof Object.is ? Object.is : is;
    var useState2 = React.useState;
    var useEffect2 = React.useEffect;
    var useLayoutEffect = React.useLayoutEffect;
    var useDebugValue2 = React.useDebugValue;
    function useSyncExternalStore$2(subscribe, getSnapshot) {
      var value = getSnapshot(), _useState = useState2({ inst: { value, getSnapshot } }), inst = _useState[0].inst, forceUpdate = _useState[1];
      useLayoutEffect(
        function() {
          inst.value = value;
          inst.getSnapshot = getSnapshot;
          checkIfSnapshotChanged(inst) && forceUpdate({ inst });
        },
        [subscribe, value, getSnapshot]
      );
      useEffect2(
        function() {
          checkIfSnapshotChanged(inst) && forceUpdate({ inst });
          return subscribe(function() {
            checkIfSnapshotChanged(inst) && forceUpdate({ inst });
          });
        },
        [subscribe]
      );
      useDebugValue2(value);
      return value;
    }
    function checkIfSnapshotChanged(inst) {
      var latestGetSnapshot = inst.getSnapshot;
      inst = inst.value;
      try {
        var nextValue = latestGetSnapshot();
        return !objectIs(inst, nextValue);
      } catch (error) {
        return true;
      }
    }
    function useSyncExternalStore$1(subscribe, getSnapshot) {
      return getSnapshot();
    }
    var shim = "undefined" === typeof window || "undefined" === typeof window.document || "undefined" === typeof window.document.createElement ? useSyncExternalStore$1 : useSyncExternalStore$2;
    exports.useSyncExternalStore = void 0 !== React.useSyncExternalStore ? React.useSyncExternalStore : shim;
  }
});

// node_modules/use-sync-external-store/cjs/use-sync-external-store-shim.development.js
var require_use_sync_external_store_shim_development = __commonJS({
  "node_modules/use-sync-external-store/cjs/use-sync-external-store-shim.development.js"(exports) {
    "use strict";
    "production" !== process.env.NODE_ENV && (function() {
      function is(x, y) {
        return x === y && (0 !== x || 1 / x === 1 / y) || x !== x && y !== y;
      }
      function useSyncExternalStore$2(subscribe, getSnapshot) {
        didWarnOld18Alpha || void 0 === React.startTransition || (didWarnOld18Alpha = true, console.error(
          "You are using an outdated, pre-release alpha of React 18 that does not support useSyncExternalStore. The use-sync-external-store shim will not work correctly. Upgrade to a newer pre-release."
        ));
        var value = getSnapshot();
        if (!didWarnUncachedGetSnapshot) {
          var cachedValue = getSnapshot();
          objectIs(value, cachedValue) || (console.error(
            "The result of getSnapshot should be cached to avoid an infinite loop"
          ), didWarnUncachedGetSnapshot = true);
        }
        cachedValue = useState2({
          inst: { value, getSnapshot }
        });
        var inst = cachedValue[0].inst, forceUpdate = cachedValue[1];
        useLayoutEffect(
          function() {
            inst.value = value;
            inst.getSnapshot = getSnapshot;
            checkIfSnapshotChanged(inst) && forceUpdate({ inst });
          },
          [subscribe, value, getSnapshot]
        );
        useEffect2(
          function() {
            checkIfSnapshotChanged(inst) && forceUpdate({ inst });
            return subscribe(function() {
              checkIfSnapshotChanged(inst) && forceUpdate({ inst });
            });
          },
          [subscribe]
        );
        useDebugValue2(value);
        return value;
      }
      function checkIfSnapshotChanged(inst) {
        var latestGetSnapshot = inst.getSnapshot;
        inst = inst.value;
        try {
          var nextValue = latestGetSnapshot();
          return !objectIs(inst, nextValue);
        } catch (error) {
          return true;
        }
      }
      function useSyncExternalStore$1(subscribe, getSnapshot) {
        return getSnapshot();
      }
      "undefined" !== typeof __REACT_DEVTOOLS_GLOBAL_HOOK__ && "function" === typeof __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStart && __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStart(Error());
      var React = require_react(), objectIs = "function" === typeof Object.is ? Object.is : is, useState2 = React.useState, useEffect2 = React.useEffect, useLayoutEffect = React.useLayoutEffect, useDebugValue2 = React.useDebugValue, didWarnOld18Alpha = false, didWarnUncachedGetSnapshot = false, shim = "undefined" === typeof window || "undefined" === typeof window.document || "undefined" === typeof window.document.createElement ? useSyncExternalStore$1 : useSyncExternalStore$2;
      exports.useSyncExternalStore = void 0 !== React.useSyncExternalStore ? React.useSyncExternalStore : shim;
      "undefined" !== typeof __REACT_DEVTOOLS_GLOBAL_HOOK__ && "function" === typeof __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStop && __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStop(Error());
    })();
  }
});

// node_modules/use-sync-external-store/shim/index.js
var require_shim = __commonJS({
  "node_modules/use-sync-external-store/shim/index.js"(exports, module) {
    "use strict";
    if (process.env.NODE_ENV === "production") {
      module.exports = require_use_sync_external_store_shim_production();
    } else {
      module.exports = require_use_sync_external_store_shim_development();
    }
  }
});

// node_modules/use-sync-external-store/cjs/use-sync-external-store-shim/with-selector.production.js
var require_with_selector_production = __commonJS({
  "node_modules/use-sync-external-store/cjs/use-sync-external-store-shim/with-selector.production.js"(exports) {
    "use strict";
    var React = require_react();
    var shim = require_shim();
    function is(x, y) {
      return x === y && (0 !== x || 1 / x === 1 / y) || x !== x && y !== y;
    }
    var objectIs = "function" === typeof Object.is ? Object.is : is;
    var useSyncExternalStore = shim.useSyncExternalStore;
    var useRef2 = React.useRef;
    var useEffect2 = React.useEffect;
    var useMemo = React.useMemo;
    var useDebugValue2 = React.useDebugValue;
    exports.useSyncExternalStoreWithSelector = function(subscribe, getSnapshot, getServerSnapshot, selector, isEqual) {
      var instRef = useRef2(null);
      if (null === instRef.current) {
        var inst = { hasValue: false, value: null };
        instRef.current = inst;
      } else inst = instRef.current;
      instRef = useMemo(
        function() {
          function memoizedSelector(nextSnapshot) {
            if (!hasMemo) {
              hasMemo = true;
              memoizedSnapshot = nextSnapshot;
              nextSnapshot = selector(nextSnapshot);
              if (void 0 !== isEqual && inst.hasValue) {
                var currentSelection = inst.value;
                if (isEqual(currentSelection, nextSnapshot))
                  return memoizedSelection = currentSelection;
              }
              return memoizedSelection = nextSnapshot;
            }
            currentSelection = memoizedSelection;
            if (objectIs(memoizedSnapshot, nextSnapshot)) return currentSelection;
            var nextSelection = selector(nextSnapshot);
            if (void 0 !== isEqual && isEqual(currentSelection, nextSelection))
              return memoizedSnapshot = nextSnapshot, currentSelection;
            memoizedSnapshot = nextSnapshot;
            return memoizedSelection = nextSelection;
          }
          var hasMemo = false, memoizedSnapshot, memoizedSelection, maybeGetServerSnapshot = void 0 === getServerSnapshot ? null : getServerSnapshot;
          return [
            function() {
              return memoizedSelector(getSnapshot());
            },
            null === maybeGetServerSnapshot ? void 0 : function() {
              return memoizedSelector(maybeGetServerSnapshot());
            }
          ];
        },
        [getSnapshot, getServerSnapshot, selector, isEqual]
      );
      var value = useSyncExternalStore(subscribe, instRef[0], instRef[1]);
      useEffect2(
        function() {
          inst.hasValue = true;
          inst.value = value;
        },
        [value]
      );
      useDebugValue2(value);
      return value;
    };
  }
});

// node_modules/use-sync-external-store/cjs/use-sync-external-store-shim/with-selector.development.js
var require_with_selector_development = __commonJS({
  "node_modules/use-sync-external-store/cjs/use-sync-external-store-shim/with-selector.development.js"(exports) {
    "use strict";
    "production" !== process.env.NODE_ENV && (function() {
      function is(x, y) {
        return x === y && (0 !== x || 1 / x === 1 / y) || x !== x && y !== y;
      }
      "undefined" !== typeof __REACT_DEVTOOLS_GLOBAL_HOOK__ && "function" === typeof __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStart && __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStart(Error());
      var React = require_react(), shim = require_shim(), objectIs = "function" === typeof Object.is ? Object.is : is, useSyncExternalStore = shim.useSyncExternalStore, useRef2 = React.useRef, useEffect2 = React.useEffect, useMemo = React.useMemo, useDebugValue2 = React.useDebugValue;
      exports.useSyncExternalStoreWithSelector = function(subscribe, getSnapshot, getServerSnapshot, selector, isEqual) {
        var instRef = useRef2(null);
        if (null === instRef.current) {
          var inst = { hasValue: false, value: null };
          instRef.current = inst;
        } else inst = instRef.current;
        instRef = useMemo(
          function() {
            function memoizedSelector(nextSnapshot) {
              if (!hasMemo) {
                hasMemo = true;
                memoizedSnapshot = nextSnapshot;
                nextSnapshot = selector(nextSnapshot);
                if (void 0 !== isEqual && inst.hasValue) {
                  var currentSelection = inst.value;
                  if (isEqual(currentSelection, nextSnapshot))
                    return memoizedSelection = currentSelection;
                }
                return memoizedSelection = nextSnapshot;
              }
              currentSelection = memoizedSelection;
              if (objectIs(memoizedSnapshot, nextSnapshot))
                return currentSelection;
              var nextSelection = selector(nextSnapshot);
              if (void 0 !== isEqual && isEqual(currentSelection, nextSelection))
                return memoizedSnapshot = nextSnapshot, currentSelection;
              memoizedSnapshot = nextSnapshot;
              return memoizedSelection = nextSelection;
            }
            var hasMemo = false, memoizedSnapshot, memoizedSelection, maybeGetServerSnapshot = void 0 === getServerSnapshot ? null : getServerSnapshot;
            return [
              function() {
                return memoizedSelector(getSnapshot());
              },
              null === maybeGetServerSnapshot ? void 0 : function() {
                return memoizedSelector(maybeGetServerSnapshot());
              }
            ];
          },
          [getSnapshot, getServerSnapshot, selector, isEqual]
        );
        var value = useSyncExternalStore(subscribe, instRef[0], instRef[1]);
        useEffect2(
          function() {
            inst.hasValue = true;
            inst.value = value;
          },
          [value]
        );
        useDebugValue2(value);
        return value;
      };
      "undefined" !== typeof __REACT_DEVTOOLS_GLOBAL_HOOK__ && "function" === typeof __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStop && __REACT_DEVTOOLS_GLOBAL_HOOK__.registerInternalModuleStop(Error());
    })();
  }
});

// node_modules/use-sync-external-store/shim/with-selector.js
var require_with_selector = __commonJS({
  "node_modules/use-sync-external-store/shim/with-selector.js"(exports, module) {
    "use strict";
    if (process.env.NODE_ENV === "production") {
      module.exports = require_with_selector_production();
    } else {
      module.exports = require_with_selector_development();
    }
  }
});

// node_modules/zustand/esm/index.mjs
function useStore(api2, selector = identity, equalityFn) {
  if ((import.meta.env ? import.meta.env.MODE : void 0) !== "production" && equalityFn && !didWarnAboutEqualityFn) {
    console.warn(
      "[DEPRECATED] Use `createWithEqualityFn` instead of `create` or use `useStoreWithEqualityFn` instead of `useStore`. They can be imported from 'zustand/traditional'. https://github.com/pmndrs/zustand/discussions/1937"
    );
    didWarnAboutEqualityFn = true;
  }
  const slice = useSyncExternalStoreWithSelector(
    api2.subscribe,
    api2.getState,
    api2.getServerState || api2.getInitialState,
    selector,
    equalityFn
  );
  useDebugValue(slice);
  return slice;
}
var import_react, import_with_selector, useDebugValue, useSyncExternalStoreWithSelector, didWarnAboutEqualityFn, identity, createImpl, create;
var init_esm = __esm({
  "node_modules/zustand/esm/index.mjs"() {
    init_vanilla();
    init_vanilla();
    import_react = __toESM(require_react(), 1);
    import_with_selector = __toESM(require_with_selector(), 1);
    ({ useDebugValue } = import_react.default);
    ({ useSyncExternalStoreWithSelector } = import_with_selector.default);
    didWarnAboutEqualityFn = false;
    identity = (arg) => arg;
    createImpl = (createState) => {
      if ((import.meta.env ? import.meta.env.MODE : void 0) !== "production" && typeof createState !== "function") {
        console.warn(
          "[DEPRECATED] Passing a vanilla store will be unsupported in a future version. Instead use `import { useStore } from 'zustand'`."
        );
      }
      const api2 = typeof createState === "function" ? createStore(createState) : createState;
      const useBoundStore = (selector, equalityFn) => useStore(api2, selector, equalityFn);
      Object.assign(useBoundStore, api2);
      return useBoundStore;
    };
    create = (createState) => createState ? createImpl(createState) : createImpl;
  }
});

// src/lib/xtermTheme.ts
function clampCodeFontSize(raw, fallback) {
  if (typeof raw !== "number" || !Number.isFinite(raw)) return fallback;
  return Math.min(24, Math.max(9, Math.round(raw)));
}
function applyTerminalFontSize(px) {
  for (const s of liveScreens) {
    s.term.options.fontSize = px;
    s.refit();
  }
}
var DEFAULT_VIEWER_FONT_SIZE, DEFAULT_TERMINAL_FONT_SIZE, liveScreens;
var init_xtermTheme = __esm({
  "src/lib/xtermTheme.ts"() {
    "use strict";
    DEFAULT_VIEWER_FONT_SIZE = 14;
    DEFAULT_TERMINAL_FONT_SIZE = 14;
    liveScreens = /* @__PURE__ */ new Set();
  }
});

// src/lib/marketplaceDefaults.ts
function marketSourceKey(m) {
  return `${m.repo}\0${m.path ?? ""}\0${m.git_ref ?? ""}`;
}
function dropRetired(rows) {
  const gone = new Set(RETIRED_MARKETPLACES);
  return rows.filter((m) => {
    if (m.path || m.git_ref) return true;
    return !gone.has(m.repo.trim().toLowerCase());
  });
}
function mergeShippedMarketplaces(rows, shipped, fileVersion, currentVersion) {
  const kept = dropRetired(rows);
  if (fileVersion >= currentVersion) return kept;
  const fresh = dropRetired(shipped);
  const have = new Set(kept.map(marketSourceKey));
  const missing = fresh.filter((m) => !have.has(marketSourceKey(m)));
  return missing.length === 0 ? kept : [...kept, ...missing];
}
var RETIRED_MARKETPLACES;
var init_marketplaceDefaults = __esm({
  "src/lib/marketplaceDefaults.ts"() {
    "use strict";
    RETIRED_MARKETPLACES = ["anthropics/claude-plugins-official"];
  }
});

// src/types/providers.ts
function normalizeRunMode(value) {
  return value === "code" ? "code" : "chat";
}
var init_providers = __esm({
  "src/types/providers.ts"() {
    "use strict";
  }
});

// src/types/mcp.ts
var init_mcp = __esm({
  "src/types/mcp.ts"() {
    "use strict";
  }
});

// src/types/settings.ts
var init_settings = __esm({
  "src/types/settings.ts"() {
    "use strict";
  }
});

// src/types/chat.ts
var init_chat = __esm({
  "src/types/chat.ts"() {
    "use strict";
  }
});

// src/types/trace.ts
var init_trace = __esm({
  "src/types/trace.ts"() {
    "use strict";
  }
});

// src/types/market.ts
var init_market = __esm({
  "src/types/market.ts"() {
    "use strict";
  }
});

// src/types/coderApi.ts
var init_coderApi = __esm({
  "src/types/coderApi.ts"() {
    "use strict";
  }
});

// src/types.ts
var init_types = __esm({
  "src/types.ts"() {
    "use strict";
    init_providers();
    init_mcp();
    init_settings();
    init_chat();
    init_trace();
    init_market();
    init_coderApi();
  }
});

// src/lib/ownerQuestions.ts
function ownerQuestionKey(q) {
  return `${q.chatId}:${q.at}:${q.question.slice(0, KEY_TEXT_CHARS)}`;
}
var KEY_TEXT_CHARS;
var init_ownerQuestions = __esm({
  "src/lib/ownerQuestions.ts"() {
    "use strict";
    KEY_TEXT_CHARS = 60;
  }
});

// src/lib/fs.ts
var api;
var init_fs = __esm({
  "src/lib/fs.ts"() {
    "use strict";
    api = {
      getSidecarUrl: () => window.coder.getSidecarUrl(),
      probeSidecar: () => window.coder.probeSidecar(),
      getEnv: (key) => window.coder.getEnv(key),
      googleSignIn: (clientId, clientSecret, scope) => window.coder.googleSignIn(clientId, clientSecret, scope),
      selectFolder: () => window.coder.selectFolder(),
      saveMediaAs: (path, defaultName, dataUrl) => window.coder.saveMediaAs?.(path, defaultName, dataUrl) ?? null,
      /** True only when the bridge really carries the native save dialog (the
       *  desktop shell). Web mode has none, and a stub answering `null` is
       *  indistinguishable from "user cancelled" — so `downloadMedia` asks this
       *  instead of testing `api.saveMediaAs`, which is always a function. */
      hasNativeSaveMediaAs: () => Boolean(window.coder.saveMediaAs),
      selectFile: (startDir) => window.coder.selectFile(startDir),
      importFile: (absPath) => window.coder.importFile(absPath),
      fsList: (root, rel) => window.coder.fsList(root, rel),
      fsWalk: (root) => window.coder.fsWalk(root),
      fsRead: (root, rel) => window.coder.fsRead(root, rel),
      fsWrite: (root, rel, content) => window.coder.fsWrite(root, rel, content),
      fsDelete: (root, rel) => window.coder.fsDelete(root, rel),
      fsCopy: (root, from, to) => window.coder.fsCopy(root, from, to),
      fsRename: (root, from, to) => window.coder.fsRename(root, from, to),
      coderList: (rel) => window.coder.coderList(rel),
      coderRead: (rel) => window.coder.coderRead(rel),
      coderWrite: (rel, content) => window.coder.coderWrite(rel, content),
      coderDelete: (rel) => window.coder.coderDelete(rel),
      searchContent: (root, query) => window.coder.searchContent(root, query),
      readImage: (absPath) => window.coder.readImage(absPath),
      readPdfBase64: (absPath) => window.coder.readPdfBase64(absPath),
      normalizeImage: (absPath) => window.coder.normalizeImage(absPath),
      captureScreen: () => window.coder.captureScreen(),
      computerPermissions: () => window.coder.computerPermissions(),
      requestScreenRecording: () => window.coder.requestScreenRecording(),
      getPathForFile: (file) => window.coder.getPathForFile(file),
      // Multi-user desks (desktop only — the web bridge answers a single desk).
      usersList: () => window.coder.usersList?.() ?? Promise.resolve([]),
      usersAdd: (name, color, pin, username, password) => window.coder.usersAdd?.(name, color, pin, username, password) ?? Promise.resolve(null),
      usersRemove: (userId) => window.coder.usersRemove?.(userId) ?? Promise.resolve(false),
      usersSetPin: (userId, pin) => window.coder.usersSetPin?.(userId, pin) ?? Promise.resolve(false),
      usersSetPassword: (userId, password) => window.coder.usersSetPassword?.(userId, password) ?? Promise.resolve(false),
      usersVerifyPin: (userId, pin) => window.coder.usersVerifyPin?.(userId, pin) ?? Promise.resolve(true),
      usersCanManage: () => window.coder.usersCanManage?.() ?? Promise.resolve(true),
      currentUser: () => window.coder.currentUser?.() ?? Promise.resolve(null),
      setCurrentUser: (userId, pin) => window.coder.setCurrentUser?.(userId, pin) ?? Promise.resolve(true),
      storeGet: (key) => window.coder.storeGet(key),
      storeSet: (key, value) => window.coder.storeSet(key, value),
      /** Set ONE support thread's reply mode straight on its row — see
       *  `setChatSocialMode` in store.ts for why this must not ride `persist()`. */
      socialSetThreadMode: (chatId, mode) => window.coder.socialSetThreadMode?.(chatId, mode) ?? Promise.resolve(false),
      /** ASK-CARD answer: the owner's reply to an escalated question, delivered
       *  without ever typing into the customer chat's composer. */
      socialAnswerQuestion: (chatId, answer) => window.coder.socialAnswerQuestion?.(chatId, answer) ?? Promise.resolve(false),
      chatGet: (id, opts) => window.coder.chatGet(id, opts),
      getDataPath: () => window.coder.getDataPath(),
      defaultWorkspaceDir: () => window.coder.defaultWorkspaceDir?.() ?? Promise.resolve(""),
      hasSettingsFile: () => window.coder.hasSettingsFile(),
      moveDataPath: (p) => window.coder.moveDataPath(p),
      onSidecarChanged: (cb) => window.coder.onSidecarChanged(cb),
      onSidecarDead: (cb) => window.coder.onSidecarDead(cb),
      onFlushPersist: (cb) => window.coder.onFlushPersist(cb),
      onTelegramChat: (cb) => window.coder.onTelegramChat(cb),
      flushPersistDone: () => window.coder.flushPersistDone(),
      onMigrateProgress: (cb) => window.coder.onMigrateProgress(cb),
      createBackup: (destDir) => window.coder.createBackup(destDir),
      cancelBackup: () => window.coder.cancelBackup(),
      onBackupProgress: (cb) => window.coder.onBackupProgress(cb),
      backupInfo: (path) => window.coder.backupInfo(path),
      restoreBackup: (path) => window.coder.restoreBackup(path),
      onRestoreProgress: (cb) => window.coder.onRestoreProgress(cb),
      restartApp: () => window.coder.restartApp(),
      openFileExternal: async (absPath, editor) => {
        try {
          const fn = window.coder?.openFileExternal;
          if (typeof fn !== "function") {
            return { ok: false, error: "External open is unavailable (the desktop bridge is outdated \u2014 rebuild the app)." };
          }
          const res = await fn.call(window.coder, absPath, editor);
          if (res && typeof res.ok === "boolean") return res;
          return { ok: false, error: "External open is unavailable in this environment." };
        } catch (err) {
          return { ok: false, error: err instanceof Error ? err.message : String(err) };
        }
      },
      openWorkspaceFolder: async (dir) => {
        try {
          const fn = window.coder?.openWorkspaceFolder;
          if (typeof fn !== "function") {
            return { ok: false, error: "Reveal in file manager is unavailable (the desktop bridge is outdated \u2014 rebuild the app)." };
          }
          const res = await fn.call(window.coder, dir);
          if (res && typeof res.ok === "boolean") return res;
          return { ok: false, error: "Reveal in file manager is unavailable in this environment." };
        } catch (err) {
          return { ok: false, error: err instanceof Error ? err.message : String(err) };
        }
      },
      openWorkspaceTerminal: async (dir) => {
        try {
          const fn = window.coder?.openWorkspaceTerminal;
          if (typeof fn !== "function") {
            return { ok: false, error: "Terminal open is unavailable (the desktop bridge is outdated \u2014 rebuild the app)." };
          }
          const res = await fn.call(window.coder, dir);
          if (res && typeof res.ok === "boolean") return res;
          return { ok: false, error: "Terminal open is unavailable in this environment." };
        } catch (err) {
          return { ok: false, error: err instanceof Error ? err.message : String(err) };
        }
      }
    };
  }
});

// src/lib/bidi.ts
var PERSIAN_RANGE, RTL_CHAR_RE, FA_DIGITS, DIGITS_RE, LINE_RANGE_RE, LINE_RANGE_CONN_RE, PATH_RE, BARE_RANGE_FENCE_RE, RTL_CHAR_ALL_RE, MIXED_WORD_RE, SCRIPT_BOUNDARY_RE;
var init_bidi = __esm({
  "src/lib/bidi.ts"() {
    "use strict";
    PERSIAN_RANGE = "\\u0600-\\u06FF\\u0750-\\u077F\\u08A0-\\u08FF\\uFB50-\\uFDFF\\uFE70-\\uFEFF";
    RTL_CHAR_RE = new RegExp(`[${PERSIAN_RANGE}]`);
    FA_DIGITS = "\u06F0\u06F1\u06F2\u06F3\u06F4\u06F5\u06F6\u06F7\u06F8\u06F9";
    DIGITS_RE = `[0-9${FA_DIGITS}]`;
    LINE_RANGE_RE = new RegExp(
      `\u062E\u0637\\s*(${DIGITS_RE}+)(?:\\s*[-\u2013\u2014~]\\s*(${DIGITS_RE}+))?`
    );
    LINE_RANGE_CONN_RE = new RegExp(
      `\u062E\u0637\\s*(${DIGITS_RE}+)\\s+(?:\u062A\u0627|\u0627\u0644\u06CC)\\s+(${DIGITS_RE}+)`
    );
    PATH_RE = new RegExp(
      `((?:[\\w\\/\\\\-]+\\.)*[\\w\\/\\\\-]+\\.\\w+)(?=:?(?:${DIGITS_RE}+|$))(?::(${DIGITS_RE}+)(?:-(${DIGITS_RE}+))?)?`
    );
    BARE_RANGE_FENCE_RE = new RegExp(
      "^```\\s*([\\w-]+):(" + DIGITS_RE + "+)-(" + DIGITS_RE + "+)\\s*$"
    );
    RTL_CHAR_ALL_RE = new RegExp(`[${PERSIAN_RANGE}]`, "g");
    MIXED_WORD_RE = new RegExp(
      `([${PERSIAN_RANGE}])([A-Za-z0-9_])|([A-Za-z0-9_])([${PERSIAN_RANGE}])`,
      "g"
    );
    SCRIPT_BOUNDARY_RE = new RegExp(
      `([${PERSIAN_RANGE}])([A-Za-z0-9_])|([A-Za-z0-9_])([${PERSIAN_RANGE}])`,
      "g"
    );
  }
});

// src/lib/historyWindow.ts
var init_historyWindow = __esm({
  "src/lib/historyWindow.ts"() {
    "use strict";
  }
});

// src/lib/context.ts
function modelReasoning(provider, model) {
  if (!provider) return null;
  const manual = provider.manualReasoningMap ?? {};
  const directManual = manual[model];
  if (typeof directManual === "boolean") return directManual;
  const prefixedManual = manual[`${provider.id ?? ""}/${model}`];
  if (typeof prefixedManual === "boolean") return prefixedManual;
  const observed = provider.observedReasoningMap ?? {};
  const directObserved = observed[model];
  if (typeof directObserved === "boolean") return directObserved;
  const prefixedObserved = observed[`${provider.id ?? ""}/${model}`];
  if (typeof prefixedObserved === "boolean") return prefixedObserved;
  const map = provider.reasoningMap ?? {};
  const direct = map[model];
  if (typeof direct === "boolean") return direct;
  const prefixed = map[`${provider.id ?? ""}/${model}`];
  return typeof prefixed === "boolean" ? prefixed : null;
}
var PERSIAN_CHAR;
var init_context = __esm({
  "src/lib/context.ts"() {
    "use strict";
    init_bidi();
    init_historyWindow();
    PERSIAN_CHAR = new RegExp(`[${PERSIAN_RANGE}\\u200C\\u200D]`);
  }
});

// src/lib/retry.ts
var RESUME_CLOCK_GAP_MS;
var init_retry = __esm({
  "src/lib/retry.ts"() {
    "use strict";
    RESUME_CLOCK_GAP_MS = 5 * 6e4;
  }
});

// src/lib/stt.ts
var init_stt = __esm({
  "src/lib/stt.ts"() {
    "use strict";
    init_bidi();
  }
});

// src/lib/api.ts
async function isSidecarAlive(url) {
  try {
    const res = await fetch(`${url}/health`, { signal: AbortSignal.timeout(1500) });
    return res.ok;
  } catch {
    return false;
  }
}
function noteSidecarUrl(url) {
  lastSidecarUrl = url;
}
async function ensureSidecar() {
  if (sidecarInFlight) return sidecarInFlight;
  const p = (async () => {
    if (sidecarUrl) {
      const probeFresh = Date.now() - sidecarProbedAt < SIDECAR_PROBE_TTL_MS;
      if (probeFresh || await isSidecarAlive(sidecarUrl)) {
        sidecarProbedAt = Date.now();
        noteSidecarUrl(sidecarUrl);
        return sidecarUrl;
      }
      sidecarProbedAt = 0;
      sidecarUrl = null;
    }
    let timer;
    try {
      const url = await Promise.race([
        // The IPC itself can throw when the bridge is missing (a bare browser,
        // a harness without the preload) — and it throws SYNCHRONOUSLY, so a
        // bare `.catch()` would never attach. Wrapping it in a promise keeps
        // the contract below: this function never rejects, and a missing
        // bridge is just "no backend", which every caller already handles.
        Promise.resolve().then(() => api.getSidecarUrl()).catch(() => null),
        new Promise((resolve) => {
          timer = setTimeout(() => resolve(null), SIDECAR_RESOLVE_TIMEOUT_MS);
        })
      ]);
      if (url) sidecarUrl = url;
      if (sidecarUrl && await isSidecarAlive(sidecarUrl)) {
        sidecarProbedAt = Date.now();
      } else {
        sidecarProbedAt = 0;
      }
      noteSidecarUrl(sidecarUrl);
      return sidecarUrl;
    } finally {
      clearTimeout(timer);
    }
  })();
  sidecarInFlight = p;
  p.finally(() => {
    if (sidecarInFlight === p) sidecarInFlight = null;
  });
  return p;
}
function providerKeys(cfg) {
  const raw = Array.isArray(cfg.apiKeys) ? cfg.apiKeys : [];
  const out = raw.filter((k) => typeof k === "string" && k.trim() !== "");
  if (typeof cfg.apiKey === "string" && cfg.apiKey.trim() !== "" && !out.includes(cfg.apiKey.trim())) out.push(cfg.apiKey.trim());
  return out;
}
async function pushSlotModel(slot, model) {
  const url = await ensureSidecar();
  if (!url) return;
  try {
    await fetch(`${url}/chat/slot_model`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ slot, model })
    });
  } catch {
  }
}
async function requestChatTitle(params) {
  const none = { title: null, usage: null };
  const url = await ensureSidecar();
  if (!url) {
    console.warn("[title] sidecar unreachable \u2014 keeping default chat title");
    return none;
  }
  try {
    const res = await fetch(`${url}/chats/title`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        provider: params.provider.kind,
        provider_id: params.provider.id,
        api_keys: providerKeys(params.provider),
        base_url: params.provider.baseUrl,
        model: params.provider.model,
        subagent_models: params.subagentModels ?? {},
        subagent_thinking: params.subagentThinking ?? {},
        tool_fallbacks: params.toolFallbacks ?? {},
        providers: params.providers ?? {},
        model_reasoning: params.modelReasoning ?? false,
        text: params.text,
        chat_id: params.chatId ?? ""
      }),
      // Long budget so the whole backend fallback chain fits inside one
      // request: each candidate gets a 30s window (a timed-out candidate and
      // the next one alone already spend 60s), and the chain is the user's own
      // try order — aborting at 90s killed the later rungs mid-flight, so a
      // model that would have answered never got the chance. Fire-and-forget:
      // it never blocks the turn.
      signal: AbortSignal.timeout(3e5)
    });
    if (!res.ok) {
      console.warn(`[title] sidecar answered ${res.status} \u2014 keeping default chat title`);
      return none;
    }
    const data = await res.json().catch(() => ({}));
    const title = typeof data.title === "string" ? data.title.trim() : "";
    if (!title) {
      const why = typeof data.error === "string" && data.error.trim() ? ` \u2014 ${data.error}` : "";
      console.warn(`[title] no title reply \u2014 keeping default chat title${why}`);
    } else console.info("[title] got title:", title, (params.chatId ?? "").slice(-6));
    return { title: title || null, usage: data.usage ?? null };
  } catch (err) {
    console.warn("[title] request failed \u2014 keeping default chat title", err);
    return none;
  }
}
async function listMcp() {
  const url = await ensureSidecar();
  if (!url) return { mcpServers: {}, builtins: [] };
  try {
    const res = await fetch(`${url}/plugins/mcp`);
    if (!res.ok) return { mcpServers: {}, builtins: [] };
    const data = await res.json();
    const out = {};
    const dirs = {};
    for (const r of data.connectors ?? []) {
      if (!r.name || r.plugin_enabled === false) continue;
      out[r.name] = r.cfg ?? {};
      if (r.dir) dirs[r.name] = r.dir;
    }
    return { mcpServers: out, builtins: [], dirs };
  } catch {
    return { mcpServers: {}, builtins: [] };
  }
}
async function saveMcp(name, cfg) {
  const url = await ensureSidecar();
  if (!url) return;
  try {
    await fetch(`${url}/plugins/mcp/save`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name, cfg })
    });
  } catch {
  }
}
async function deleteMcp(name) {
  const url = await ensureSidecar();
  if (!url) return;
  try {
    await fetch(`${url}/plugins/mcp/delete`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name })
    });
  } catch {
  }
}
var sidecarUrl, sidecarInFlight, SIDECAR_RESOLVE_TIMEOUT_MS, SIDECAR_PROBE_TTL_MS, sidecarProbedAt, lastSidecarUrl;
var init_api = __esm({
  "src/lib/api.ts"() {
    "use strict";
    init_fs();
    init_context();
    init_retry();
    init_stt();
    sidecarUrl = null;
    sidecarInFlight = null;
    SIDECAR_RESOLVE_TIMEOUT_MS = 1e4;
    SIDECAR_PROBE_TTL_MS = 2e3;
    sidecarProbedAt = 0;
    api.onSidecarChanged(() => {
      sidecarUrl = null;
      noteSidecarUrl(null);
      sidecarInFlight = null;
      sidecarProbedAt = 0;
    });
    api.onSidecarDead(() => {
      sidecarUrl = null;
      noteSidecarUrl(null);
      sidecarInFlight = null;
      sidecarProbedAt = 0;
    });
    lastSidecarUrl = null;
  }
});

// src/lib/modes.ts
function normalizeMode(id) {
  if (id === "chat") return "ask";
  if (id === "codewriter") return "build";
  return id || "ask";
}
var BUILTIN_MODES, BUILTIN_IDS, FALLBACK_MODE;
var init_modes = __esm({
  "src/lib/modes.ts"() {
    "use strict";
    BUILTIN_MODES = [
      {
        id: "ask",
        label: "Ask",
        icon: "chat",
        description: "Mentor mode: short, simple answers in plain words \u2014 which file, which line, what to change. Expands only when you ask for detail. Reads and inspects freely (files, shell, web); never writes.",
        capabilities: { readFiles: true, writeFiles: false, runTerminal: true, web: true }
      },
      {
        id: "plan",
        label: "Plan",
        icon: "list",
        description: "Plans the work: a short, scannable step list naming the files it touches, for Build mode to execute. Reads and inspects freely; never writes.",
        capabilities: { readFiles: true, writeFiles: false, runTerminal: true, web: true }
      },
      {
        id: "build",
        label: "Build",
        icon: "code",
        description: "Write and edit code, run commands. Full access to your project \u2014 the edit is the artifact, the reply is a short report of what changed.",
        capabilities: { readFiles: true, writeFiles: true, runTerminal: true, web: true }
      }
    ];
    BUILTIN_IDS = new Set(BUILTIN_MODES.map((m) => m.id));
    FALLBACK_MODE = BUILTIN_MODES[0];
  }
});

// src/lib/secrets.ts
function getKey() {
  if (!keyPromise) {
    const p = (async () => {
      try {
        const b64 = await window.coder.secretsGetKey();
        if (!b64) return null;
        const raw = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
        return await crypto.subtle.importKey("raw", raw, { name: "AES-GCM" }, false, ["encrypt", "decrypt"]);
      } catch {
        return null;
      }
    })();
    p.then((k) => {
      if (!k) keyPromise = null;
    }).catch(() => {
      keyPromise = null;
    });
    keyPromise = p;
  }
  return keyPromise;
}
function toB64(u8) {
  let s = "";
  for (const b of u8) s += String.fromCharCode(b);
  return btoa(s);
}
function fromB64(s) {
  const bin = atob(s);
  const out = new Uint8Array(new ArrayBuffer(bin.length));
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}
async function encryptSecret(plain) {
  if (!plain) return "";
  const k = await getKey();
  if (!k) throw new Error("encryption key unavailable \u2014 refusing to store secret in plaintext");
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv }, k, new Uint8Array(enc.encode(plain))));
  return `${PREFIX}${toB64(iv)}.${toB64(ct)}`;
}
async function decryptSecret(val) {
  if (!val || !val.startsWith(PREFIX)) return val;
  const k = await getKey();
  if (!k) return "";
  try {
    const body = val.slice(PREFIX.length);
    const sep = body.indexOf(".");
    const iv = fromB64(body.slice(0, sep));
    const ct = fromB64(body.slice(sep + 1));
    const pt = await crypto.subtle.decrypt({ name: "AES-GCM", iv }, k, ct);
    return dec.decode(pt);
  } catch {
    return "";
  }
}
async function encryptKeyList(keys) {
  if (!Array.isArray(keys)) return [];
  const out = [];
  for (const k of keys) {
    if (typeof k !== "string" || !k) continue;
    out.push(await encryptSecret(k));
  }
  return out;
}
async function decryptKeyList(keys) {
  if (!Array.isArray(keys)) return [];
  const out = [];
  for (const k of keys) {
    if (typeof k !== "string" || !k) continue;
    const d = await decryptSecret(k);
    if (d) out.push(d);
  }
  return out;
}
async function encryptProvider(p) {
  const out = { ...p };
  out.apiKeys = await encryptKeyList(p.apiKeys);
  out.headers = Array.isArray(p.headers) ? await Promise.all(
    p.headers.map(async (h) => ({ key: h.key, value: await encryptSecret(h.value || "") }))
  ) : [];
  const legacy = p.apiKey;
  if (out.apiKeys.length === 0 && typeof legacy === "string" && legacy) {
    out.apiKeys = [await encryptSecret(legacy)];
  }
  delete out.apiKey;
  return out;
}
async function decryptProvider(p) {
  const out = { ...p };
  out.apiKeys = await decryptKeyList(p.apiKeys);
  out.headers = Array.isArray(p.headers) ? await Promise.all(p.headers.map(async (h) => ({ key: h.key, value: await decryptSecret(h.value || "") }))) : [];
  const legacy = p.apiKey;
  if (out.apiKeys.length === 0 && typeof legacy === "string" && legacy) {
    const d = await decryptSecret(legacy);
    if (d) out.apiKeys = [d];
  }
  delete out.apiKey;
  return out;
}
async function encryptSettings(raw) {
  const providers = Array.isArray(raw.providers) ? await Promise.all(raw.providers.map(encryptProvider)) : raw.providers;
  const searchConsole = raw.searchConsole ? {
    ...raw.searchConsole,
    clientId: await encryptSecret(raw.searchConsole.clientId || ""),
    clientSecret: await encryptSecret(raw.searchConsole.clientSecret || ""),
    refreshToken: await encryptSecret(raw.searchConsole.refreshToken || "")
  } : raw.searchConsole;
  const searchPlugins = Array.isArray(raw.searchPlugins) ? await Promise.all(
    raw.searchPlugins.map(async (p) => ({ ...p, apiKey: await encryptSecret(p.apiKey || "") }))
  ) : raw.searchPlugins;
  const telegram = raw.telegram ? {
    ...raw.telegram,
    token: await encryptSecret(raw.telegram.token || ""),
    bots: await Promise.all(
      (raw.telegram.bots ?? []).map(async (b) => ({ ...b, token: await encryptSecret(b.token || "") }))
    )
  } : raw.telegram;
  const social = raw.social ? {
    ...raw.social,
    bots: await Promise.all(
      (raw.social.bots ?? []).map(async (b) => ({ ...b, token: await encryptSecret(b.token || "") }))
    )
  } : raw.social;
  return { ...raw, providers, searchConsole, searchPlugins, telegram, social };
}
async function decryptSettings(raw) {
  if (!raw || typeof raw !== "object") return raw;
  const providers = Array.isArray(raw.providers) ? await Promise.all(raw.providers.map(decryptProvider)) : raw.providers;
  const searchConsole = raw.searchConsole ? {
    ...raw.searchConsole,
    clientId: await decryptSecret(raw.searchConsole.clientId || ""),
    clientSecret: await decryptSecret(raw.searchConsole.clientSecret || ""),
    refreshToken: await decryptSecret(raw.searchConsole.refreshToken || "")
  } : raw.searchConsole;
  const searchPlugins = Array.isArray(raw.searchPlugins) ? await Promise.all(
    raw.searchPlugins.map(async (p) => ({ ...p, apiKey: await decryptSecret(p.apiKey || "") }))
  ) : raw.searchPlugins;
  const provider = raw.provider ? await decryptProvider(raw.provider) : raw.provider;
  const telegram = raw.telegram ? {
    ...raw.telegram,
    token: await decryptSecret(raw.telegram.token || ""),
    bots: await Promise.all(
      (raw.telegram.bots ?? []).map(async (b) => ({ ...b, token: await decryptSecret(b.token || "") }))
    )
  } : raw.telegram;
  const social = raw.social ? {
    ...raw.social,
    bots: await Promise.all(
      (raw.social.bots ?? []).map(async (b) => ({ ...b, token: await decryptSecret(b.token || "") }))
    )
  } : raw.social;
  return { ...raw, providers, searchConsole, searchPlugins, provider, telegram, social };
}
var PREFIX, keyPromise, enc, dec;
var init_secrets = __esm({
  "src/lib/secrets.ts"() {
    "use strict";
    PREFIX = "enc:v1:";
    keyPromise = null;
    enc = new TextEncoder();
    dec = new TextDecoder();
  }
});

// src/lib/provider-meta.ts
function providerMeta(kind) {
  return PROVIDER_META[kind ?? "custom"] ?? PROVIDER_META.custom;
}
function accountScopedBaseUrl(kind, accountId) {
  const template = providerMeta(kind).accountScopedBaseUrl;
  if (!template) return void 0;
  const id = accountIdFromBase(accountId).trim() || (accountId ?? "").trim();
  if (!id || /[/\\?&#{}\s]/.test(id)) return "";
  return template.replace("{account}", id);
}
function accountIdFromBase(url) {
  const raw = (url ?? "").trim();
  const at = raw.toLowerCase().indexOf("/accounts/");
  if (at < 0) return "";
  const seg = raw.slice(at + "/accounts/".length).split(/[/?#]/)[0].trim();
  return seg.includes("{") ? "" : seg;
}
var PROVIDER_META, FOREIGN_PROVIDER_PREFIXES;
var init_provider_meta = __esm({
  "src/lib/provider-meta.ts"() {
    "use strict";
    PROVIDER_META = {
      openrouter: {
        kind: "openrouter",
        label: "OpenRouter",
        name: "OpenRouter",
        requiresKey: true,
        builtin: true,
        baseUrlHint: "https://openrouter.ai/api/v1",
        defaultBaseUrl: "https://openrouter.ai/api/v1"
      },
      google: {
        kind: "google",
        label: "Google",
        name: "Google",
        requiresKey: true,
        builtin: true,
        baseUrlHint: "https://generativelanguage.googleapis.com/v1beta/openai",
        baseUrlDesc: "Gemini models via Google.",
        defaultBaseUrl: "https://generativelanguage.googleapis.com/v1beta/openai"
      },
      nvidia: {
        kind: "nvidia",
        label: "NVIDIA",
        name: "NVIDIA",
        requiresKey: true,
        builtin: true,
        baseUrlHint: "https://integrate.api.nvidia.com/v1",
        baseUrlDesc: "NVIDIA NIM hosted models.",
        defaultBaseUrl: "https://integrate.api.nvidia.com/v1"
      },
      cloudflare: {
        kind: "cloudflare",
        label: "Cloudflare",
        name: "Cloudflare",
        requiresKey: true,
        builtin: true,
        // The catalog and the chat endpoint are both account-scoped, so the account
        // id has to come from the user. It has its OWN field (`accountId`) and the
        // base URL is built from this template — the row used to carry a read-only
        // hint holding the literal template, which no user could ever fill in, so
        // every request died on "missing account id".
        accountScopedBaseUrl: "https://api.cloudflare.com/client/v4/accounts/{account}/ai/v1",
        accountIdHint: "Cloudflare dashboard \u2192 Workers & Pages \u2192 Account ID. The endpoint is built from it.",
        baseUrlDesc: "Workers AI.",
        extraHint: "The token needs Workers AI read access."
      },
      ollama: {
        kind: "ollama",
        label: "local",
        name: "local",
        requiresKey: false,
        builtin: true,
        local: true,
        editableBaseUrl: true
      },
      custom: {
        kind: "custom",
        label: "Custom API",
        name: "Custom API",
        requiresKey: false,
        builtin: false,
        editableBaseUrl: true,
        manualContextInput: true
      },
      anthropic: {
        kind: "anthropic",
        label: "Anthropic-compatible",
        name: "Anthropic",
        requiresKey: true,
        builtin: false,
        editableBaseUrl: true,
        baseUrlHint: "https://api.anthropic.com",
        baseUrlDesc: "Native Anthropic protocol (/v1/messages, x-api-key). Works with any Anthropic-compatible gateway."
      }
    };
    FOREIGN_PROVIDER_PREFIXES = /* @__PURE__ */ new Set([
      ...Object.keys(PROVIDER_META),
      "opencode"
    ]);
  }
});

// src/lib/themes.ts
var DEFAULT_THEME;
var init_themes = __esm({
  "src/lib/themes.ts"() {
    "use strict";
    DEFAULT_THEME = "codex";
  }
});

// src/lib/usage.ts
function normalizeUsageEntry(raw, chatProviderId, providerIds = []) {
  if (!raw || typeof raw !== "object") return void 0;
  if (Array.isArray(raw.entries)) {
    return raw;
  }
  const legacy = raw;
  const entries = [];
  for (const [key, v] of Object.entries(legacy)) {
    if (!v || typeof v !== "object") continue;
    const slash = key.indexOf("/");
    let providerId = chatProviderId;
    let model = key;
    if (slash > 0) {
      const prefix = key.slice(0, slash);
      if (prefix === chatProviderId) {
        model = key.slice(slash + 1);
      }
    }
    entries.push({
      providerId,
      model: normalizeUsageModel(providerId, model),
      input: v.input ?? 0,
      output: v.output ?? 0,
      cacheRead: v.cacheRead ?? 0,
      cacheWrite: v.cacheWrite ?? 0,
      lastUsed: v.lastUsed
    });
  }
  return { entries };
}
function normalizeUsageModel(providerId, model) {
  const m = (model || "").trim() || "main";
  if (m.includes("/")) {
    const prefix = m.slice(0, m.indexOf("/"));
    if (prefix === providerId) return m.slice(m.indexOf("/") + 1);
  }
  return m;
}
var init_usage = __esm({
  "src/lib/usage.ts"() {
    "use strict";
  }
});

// src/lib/thinking.ts
function supportsReasoning(modelId, kind = "openrouter", reasoning) {
  const id = (modelId || "").trim();
  if (!id) return false;
  if (typeof reasoning === "boolean") return reasoning;
  return REASONING_PATTERNS.some((re) => re.test(id));
}
var REASONING_PATTERNS;
var init_thinking = __esm({
  "src/lib/thinking.ts"() {
    "use strict";
    REASONING_PATTERNS = [
      /\b(qwen3|qwq)\b/i,
      /deepseek[-_.]?(r1|v4|v3\.1)\b/i,
      /\b(o1|o3|o4)([-._-]|$)/i,
      /\bgpt[-_.]?5/i,
      /\breason(er|ing)?\b/i,
      /\bthinking\b/i,
      /glm[-_.]?4\.(5|6)/i,
      /kimi[-_.]?k2[-_.]?thinking/i,
      /\bturbo[-_.]?reasoning/i,
      /\bexp\b.*\breason/i
    ];
  }
});

// src/lib/toolSlots.ts
function toolFallbackEntries(map) {
  const out = {};
  if (!map) return out;
  for (const slot of TOOL_FALLBACK_SLOTS) {
    const list = (map[slot] ?? []).map((r) => {
      const pid = r.providerId.trim();
      const model = r.model.trim();
      if (!pid && !model) return MAIN_MODEL_ENTRY;
      return `${pid}/${model}`;
    }).filter((entry) => !entry.startsWith("/") && !entry.endsWith("/"));
    if (list.length) out[slot] = list;
  }
  return out;
}
function isMainModelEntry(entry) {
  return MAIN_MODEL_ENTRIES.has((entry ?? "").trim().toLowerCase());
}
function otherSlotModel(models) {
  for (const key of OTHER_SLOTS) {
    const v = (models?.[key] ?? "").trim();
    if (!isMainModelEntry(v)) return v;
  }
  return "";
}
function withOtherSlotsFilled(models) {
  const out = { ...models ?? {} };
  const group = otherSlotModel(out);
  if (!group) return out;
  for (const key of OTHER_SLOTS) {
    if (isMainModelEntry(out[key])) out[key] = group;
  }
  return out;
}
var OTHER_SLOTS, TOOL_FALLBACK_SLOTS, MAIN_MODEL_ENTRY, MAIN_MODEL_ENTRIES;
var init_toolSlots = __esm({
  "src/lib/toolSlots.ts"() {
    "use strict";
    OTHER_SLOTS = ["compact", "web", "title"];
    TOOL_FALLBACK_SLOTS = ["explore", "vision", "schedule", "support", ...OTHER_SLOTS];
    MAIN_MODEL_ENTRY = "main model";
    MAIN_MODEL_ENTRIES = /* @__PURE__ */ new Set(["", "main", "main_model", "main model"]);
  }
});

// src/lib/mcpTools.ts
var init_mcpTools = __esm({
  "src/lib/mcpTools.ts"() {
    "use strict";
  }
});

// src/lib/subagents.ts
var init_subagents = __esm({
  "src/lib/subagents.ts"() {
    "use strict";
  }
});

// src/lib/toolActivity.ts
function normalizeToolName(tool) {
  const t = tool ?? "tool";
  return t === "task" || t === "subagent" ? "explore" : t;
}
function normalizeToolActivity(acts) {
  return acts.map((a) => {
    const out = a.tool === "explore" ? a : { ...a, tool: normalizeToolName(a.tool) };
    if (Array.isArray(out.children)) out.children = normalizeToolActivity(out.children);
    return out;
  });
}
var init_toolActivity = __esm({
  "src/lib/toolActivity.ts"() {
    "use strict";
    init_mcpTools();
    init_subagents();
  }
});

// src/lib/chatFocus.ts
function composerFor(chatId) {
  if (!chatId || typeof document === "undefined") return null;
  try {
    const esc = typeof CSS !== "undefined" && typeof CSS.escape === "function" ? CSS.escape(chatId) : chatId.replace(/["\\]/g, "");
    return document.querySelector(
      `[data-chat-window="${esc}"] textarea.composer-input, [data-chat-id="${esc}"] textarea.composer-input`
    );
  } catch {
    return null;
  }
}
function focusChatInputSoon(chatId, frames = 12) {
  if (!chatId || typeof document === "undefined") return;
  if (typeof requestAnimationFrame !== "function") return;
  requestAnimationFrame(() => {
    const el = composerFor(chatId);
    if (el) {
      el.focus({ preventScroll: true });
      return;
    }
    if (frames > 0) focusChatInputSoon(chatId, frames - 1);
  });
}
var init_chatFocus = __esm({
  "src/lib/chatFocus.ts"() {
    "use strict";
  }
});

// src/lib/localModels.ts
function normalizeLocalModels(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const port = Number(src.port);
  const str = (v, fallback) => typeof v === "string" && v.trim() ? v.trim() : fallback;
  return {
    port: Number.isFinite(port) && port >= 1024 && port <= 65535 ? Math.trunc(port) : DEFAULT_LOCAL_MODELS.port,
    modelsDir: typeof src.modelsDir === "string" ? src.modelsDir.trim() : "",
    autoStart: src.autoStart === true,
    ttsModelId: str(src.ttsModelId, DEFAULT_LOCAL_MODELS.ttsModelId),
    sttModelId: str(src.sttModelId, DEFAULT_LOCAL_MODELS.sttModelId),
    vadModelId: str(src.vadModelId, DEFAULT_LOCAL_MODELS.vadModelId),
    // Stored so the launcher can pass it straight to the server; the UI derives
    // it from the selected model instead of asking the user to type it.
    ttsEngine: str(src.ttsEngine, DEFAULT_LOCAL_MODELS.ttsEngine),
    hfToken: typeof src.hfToken === "string" ? src.hfToken : ""
  };
}
var DEFAULT_LOCAL_MODELS;
var init_localModels = __esm({
  "src/lib/localModels.ts"() {
    "use strict";
    DEFAULT_LOCAL_MODELS = {
      port: 8e3,
      modelsDir: "",
      autoStart: false,
      ttsModelId: "omni-voice",
      sttModelId: "whisper-fa-turbo",
      vadModelId: "silero-vad",
      ttsEngine: "omnivoice",
      hfToken: ""
    };
  }
});

// src/lib/store/data.ts
function capCompactedMessages(messages) {
  let overflow = 0;
  for (const m of messages) if (m.compacted) overflow++;
  if (overflow <= MAX_COMPACTED_PER_CHAT) return messages;
  overflow -= MAX_COMPACTED_PER_CHAT;
  const out = [];
  for (const m of messages) {
    if (m.compacted && overflow > 0) {
      overflow--;
      continue;
    }
    out.push(m);
  }
  return out;
}
function forkSeedLine(m) {
  const who = m.role === "user" ? "User" : m.role === "assistant" ? "Assistant" : "Context";
  const flat = m.content.replace(/\s+/g, " ").trim();
  const body = flat.length > FORK_SEED_CHARS_PER_MESSAGE ? `${flat.slice(0, FORK_SEED_CHARS_PER_MESSAGE).trimEnd()}\u2026` : flat;
  return `${who}: ${body}`;
}
function seedDigestLines(messages, budget) {
  const lines = [];
  let left = budget;
  for (let i = messages.length - 1; i >= 0; i--) {
    const line = forkSeedLine(messages[i]);
    if (line.length > left) break;
    left -= line.length + 1;
    lines.unshift(line);
  }
  return lines;
}
function forkSeedMessage(src, forkIndex) {
  const upto = src.messages.slice(0, forkIndex + 1);
  let lines = seedDigestLines(
    upto.filter((m) => !m.compacted && !m.modeSwitch),
    FORK_SEED_MAX_CHARS
  );
  if (lines.length === 0) {
    lines = seedDigestLines(
      upto.filter((m) => !m.modeSwitch),
      FORK_SEED_MAX_CHARS
    );
  }
  const body = lines.join("\n");
  const header = src.title && src.title !== "New chat" ? src.title : "Forked conversation";
  return {
    id: uid(),
    role: "system",
    content: `[Forked from \xAB${header}\xBB \u2014 compacted context up to the fork point]
` + (body || "(no earlier context)") + "\n[End of forked context \u2014 continue from here.]",
    // Deliberately NOT `compacted`: that flag means "folded into a summary, so
    // keep it OFF the wire" (isWireHistoryMessage), and this seed IS the wire
    // context the fork runs on. As a plain `system` message it travels like any
    // other system turn, and the send path sorts it to the FRONT of the history
    // — so the model reads it before the user's first new message.
    createdAt: Date.now()
  };
}
function lspStatusLabel(status) {
  if (!status) return null;
  if (status.phase === "done" || status.phase === "error") return null;
  const lang = (status.language ?? "").trim();
  const suffix = lang ? ` ${lang}` : "";
  if (status.phase === "updating") return `\u062F\u0631 \u062D\u0627\u0644 \u0622\u067E\u062F\u06CC\u062A LSP${suffix}...`;
  return `\u062F\u0631 \u062D\u0627\u0644 \u0646\u0635\u0628 LSP${suffix}...`;
}
function lspStatusFromEvent(ev) {
  const stage = (ev.stage ?? "").trim().toLowerCase();
  const tool = (ev.tool ?? "").trim().toLowerCase();
  const isLsp = stage === "lsp" || tool === "lsp" || tool.startsWith("lsp_");
  if (!isLsp) return null;
  const text = `${ev.summary ?? ""} ${ev.content ?? ""} ${ev.status ?? ""}`.toLowerCase();
  const updating = text.includes("updat") || text.includes("\u0622\u067E\u062F\u06CC\u062A") || text.includes("\u0628\u0647\u200C\u0631\u0648\u0632\u0631\u0633\u0627\u0646\u06CC") || text.includes("\u0628\u0631\u0648\u0632");
  const done = text.includes("done") || text.includes("complete") || ev.status === "done";
  const failed = text.includes("fail") || text.includes("error") || ev.status === "error";
  if (failed) return { phase: "error", language: ev.language };
  if (done) return { phase: "done", language: ev.language };
  return { phase: updating ? "updating" : "installing", language: ev.language };
}
var uid, MAX_COMPACTED_PER_CHAT, FORK_SEED_CHARS_PER_MESSAGE, FORK_SEED_MAX_CHARS;
var init_data = __esm({
  "src/lib/store/data.ts"() {
    "use strict";
    uid = () => `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
    MAX_COMPACTED_PER_CHAT = 50;
    FORK_SEED_CHARS_PER_MESSAGE = 600;
    FORK_SEED_MAX_CHARS = 4e3;
  }
});

// src/lib/store/sanitize.ts
function trimPersistImageValue(v) {
  if (typeof v === "string") {
    if (v.length > MAX_PERSIST_IMAGE_CHARS && v.slice(0, 80).includes("base64")) {
      return v.slice(0, MAX_PERSIST_IMAGE_CHARS) + "\u2026";
    }
    return v;
  }
  if (v && typeof v === "object") {
    const o = v;
    for (const k of ["data", "dataUrl", "url", "content"]) {
      const s = o[k];
      if (typeof s === "string" && s.length > MAX_PERSIST_IMAGE_CHARS && (s.startsWith("data:") || s.slice(0, 80).includes("base64"))) {
        return { ...o, [k]: s.slice(0, MAX_PERSIST_IMAGE_CHARS) + "\u2026" };
      }
    }
  }
  return v;
}
function sanitizeImageDataUrl(value) {
  if (typeof value !== "string") return null;
  const s = value.trim();
  if (!s.startsWith("data:")) return null;
  if (s.includes("\u2026")) return null;
  const comma = s.indexOf(",");
  if (comma < 0) return null;
  const head = s.slice(0, comma);
  let payload = s.slice(comma + 1).replace(/\s+/g, "");
  if (!payload) return null;
  if (!/;base64/i.test(head)) {
    return head.startsWith("data:image/") ? null : s;
  }
  if (/[^A-Za-z0-9+/=]/.test(payload)) return null;
  if (payload.length % 4 === 1) return null;
  payload += "=".repeat((4 - payload.length % 4) % 4);
  try {
    atob(payload);
  } catch {
    return null;
  }
  return `${head},${payload}`;
}
function trimToolActivity(acts) {
  return acts.map((a) => {
    const out = { ...a };
    if (typeof out.summary === "string" && out.summary.length > MAX_TOOL_TEXT) {
      out.summary = out.summary.slice(0, MAX_TOOL_TEXT) + "\u2026";
    }
    if (typeof out.diff === "string" && out.diff.length > MAX_TOOL_TEXT) {
      out.diff = out.diff.slice(0, MAX_TOOL_TEXT) + "\u2026";
    }
    if (out.args && typeof out.args === "object") {
      const args = {};
      for (const [k, v] of Object.entries(out.args)) {
        args[k] = typeof v === "string" && v.length > MAX_TOOL_ARG ? v.slice(0, MAX_TOOL_ARG) + "\u2026" : v;
      }
      out.args = args;
    }
    if (Array.isArray(out.children)) out.children = trimToolActivity(out.children);
    return out;
  });
}
function dedupeByKind(rows) {
  const seen = /* @__PURE__ */ new Set();
  const out = [];
  for (const r of rows) {
    if (seen.has(r.kind)) continue;
    seen.add(r.kind);
    out.push(r);
  }
  return out;
}
function migrateModePrompts(prompts) {
  const out = { ...prompts };
  if ("chat" in out && !("ask" in out)) {
    out.ask = out.chat;
    delete out.chat;
  }
  if ("codewriter" in out && !("build" in out)) {
    out.build = out.codewriter;
    delete out.codewriter;
  }
  if ("coder" in out) {
    delete out.coder;
  }
  return out;
}
var MAX_TOOL_TEXT, MAX_TOOL_ARG, MAX_PERSIST_IMAGE_CHARS, MODE_LABELS, SEARCH_PLUGIN_LABELS;
var init_sanitize = __esm({
  "src/lib/store/sanitize.ts"() {
    "use strict";
    MAX_TOOL_TEXT = 4e3;
    MAX_TOOL_ARG = 2e3;
    MAX_PERSIST_IMAGE_CHARS = 1e5;
    MODE_LABELS = { ask: "Ask", plan: "Plan", build: "Build" };
    SEARCH_PLUGIN_LABELS = {
      duckduckgo: "DuckDuckGo",
      tavily: "Tavily"
    };
  }
});

// src/lib/store/normalize.ts
function isTelegramChat(id) {
  return id.startsWith("tg-");
}
function isSocialChat(id) {
  return id.startsWith("tg-") || id.startsWith("bl-") || id.startsWith("soc-");
}
function pruneQueued(queued, now = Date.now()) {
  if (!queued || queued.length === 0) return queued;
  const kept = queued.filter((q) => !q.sent || now - (q.createdAt ?? 0) < QUEUED_SENT_GRACE_MS);
  return kept.length === queued.length ? queued : kept;
}
function sanitizeChats(chats) {
  const out = [];
  const now = Date.now();
  for (const original of chats) {
    const pruned = pruneQueued(original.queued, now);
    const c = pruned === original.queued ? original : { ...original, queued: pruned };
    const hasBody = Array.isArray(c.messages) && c.messages.length > 0;
    if (c.hydrated === false || (c.bodyStart ?? 0) > 0) {
      const {
        messages: _omitted,
        hydrated: _h,
        bodyStart: _bs,
        bodyTotal: _bt,
        ...meta
      } = c;
      out.push(meta);
      continue;
    }
    if (!hasBody) continue;
    if (c.pendingFirstMessage && !c.messages.some((m) => m.role === "user")) continue;
    const clean = { ...c };
    delete clean.pendingAsk;
    delete clean.pendingPermission;
    delete clean.bodyStart;
    delete clean.bodyTotal;
    out.push({
      ...clean,
      messages: capCompactedMessages(c.messages.map((m) => {
        const msg = { ...m };
        delete msg.retry;
        if (msg.streaming) msg.interrupted = true;
        delete msg.streaming;
        delete msg.thinking;
        delete msg.lspStatus;
        if (Array.isArray(msg.toolActivity)) {
          msg.toolActivity = trimToolActivity(msg.toolActivity);
        }
        if (Array.isArray(msg.images)) {
          msg.images = msg.images.map(trimPersistImageValue);
        }
        return msg;
      }))
    });
  }
  return out;
}
var QUEUED_SENT_GRACE_MS;
var init_normalize = __esm({
  "src/lib/store/normalize.ts"() {
    "use strict";
    init_data();
    init_sanitize();
    QUEUED_SENT_GRACE_MS = 10 * 60 * 1e3;
  }
});

// src/lib/tabOrder.ts
var init_tabOrder = __esm({
  "src/lib/tabOrder.ts"() {
    "use strict";
  }
});

// src/lib/tabBar.ts
var init_tabBar = __esm({
  "src/lib/tabBar.ts"() {
    "use strict";
    init_tabOrder();
  }
});

// src/lib/useDragReorder.ts
function moveAt(list, from, insertAt) {
  if (from < 0 || from >= list.length) return [...list];
  const next = [...list];
  const [row] = next.splice(from, 1);
  next.splice(from < insertAt ? insertAt - 1 : insertAt, 0, row);
  return next;
}
var import_react2;
var init_useDragReorder = __esm({
  "src/lib/useDragReorder.ts"() {
    "use strict";
    import_react2 = __toESM(require_react(), 1);
    init_tabBar();
  }
});

// src/lib/store/markets.ts
var ANTROPIC_SKILLS_MARKETPLACE, COMMUNITY_MARKETPLACE, SUPERPOWERS_MARKETPLACE, AGENTS_MARKETPLACE, DEFAULT_MARKETPLACES, MARKETPLACE_DEFAULTS_VERSION;
var init_markets = __esm({
  "src/lib/store/markets.ts"() {
    "use strict";
    ANTROPIC_SKILLS_MARKETPLACE = {
      repo: "anthropics/skills",
      label: "Anthropic skills",
      kind: "skills"
    };
    COMMUNITY_MARKETPLACE = {
      repo: "anthropics/claude-plugins-community",
      label: "Community",
      kind: "mcp"
    };
    SUPERPOWERS_MARKETPLACE = {
      repo: "obra/superpowers-marketplace",
      label: "Superpowers",
      kind: "plugins"
    };
    AGENTS_MARKETPLACE = {
      repo: "wshobson/agents",
      label: "Claude agents",
      kind: "skills"
    };
    DEFAULT_MARKETPLACES = [
      ANTROPIC_SKILLS_MARKETPLACE,
      COMMUNITY_MARKETPLACE,
      SUPERPOWERS_MARKETPLACE,
      AGENTS_MARKETPLACE
    ];
    MARKETPLACE_DEFAULTS_VERSION = 5;
  }
});

// src/lib/store/chats.ts
function dedupeChats(chats) {
  const seen = /* @__PURE__ */ new Set();
  const out = [];
  for (let i = chats.length - 1; i >= 0; i--) {
    const c = chats[i];
    if (!c?.id || seen.has(c.id)) continue;
    seen.add(c.id);
    out.push(c);
  }
  out.reverse();
  return out;
}
function selectLoadedChats(prev, incoming, opts) {
  const fresh = incoming && incoming.length > 0 ? incoming : [];
  if (fresh.length === 0 && prev.length > 0) {
    if (opts.settingsMissing && opts.hasSettingsFile) {
      return { chats: prev, kept: true, emptyMiss: true };
    }
    if (!opts.settingsMissing) {
      return { chats: prev, kept: true, emptyMiss: false };
    }
    return { chats: [], kept: false, emptyMiss: false };
  }
  return { chats: fresh, kept: false, emptyMiss: false };
}
var init_chats = __esm({
  "src/lib/store/chats.ts"() {
    "use strict";
  }
});

// src/lib/chatTree.ts
function nid(prefix) {
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}
function clampSize(n) {
  if (!Number.isFinite(n)) return 1;
  return Math.max(0.25, Math.min(4, n));
}
function makeLeaf(chatId, size = 1, id) {
  return { kind: "leaf", id: id ?? nid("leaf"), chatId, size: clampSize(size) };
}
function makeSplit(dir, children, size = 1, id) {
  return { kind: "split", id: id ?? nid("split"), dir, size: clampSize(size), children };
}
function dirForPos(pos) {
  if (pos === "left" || pos === "right") return "row";
  if (pos === "top" || pos === "bottom") return "col";
  return null;
}
function beforePos(pos) {
  return pos === "left" || pos === "top";
}
function bestSplitDir(width, height) {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) return "row";
  return width >= height ? "row" : "col";
}
function collectChatIds(node) {
  if (!node) return [];
  if (node.kind === "leaf") return [node.chatId];
  const out = [];
  for (const c of node.children) out.push(...collectChatIds(c));
  return out;
}
function leafCount(node) {
  if (!node) return 0;
  if (node.kind === "leaf") return 1;
  return node.children.reduce((n, c) => n + leafCount(c), 0);
}
function containsChat(node, chatId) {
  if (!node) return false;
  if (node.kind === "leaf") return node.chatId === chatId;
  return node.children.some((c) => containsChat(c, chatId));
}
function findLeafByChat(node, chatId) {
  if (!node) return null;
  if (node.kind === "leaf") return node.chatId === chatId ? node : null;
  for (const c of node.children) {
    const hit = findLeafByChat(c, chatId);
    if (hit) return hit;
  }
  return null;
}
function findParent(node, childId) {
  if (!node || node.kind !== "split") return null;
  for (const c of node.children) {
    if (c.id === childId) return node;
    if (c.kind === "split") {
      const hit = findParent(c, childId);
      if (hit) return hit;
    }
  }
  return null;
}
function removeChat(node, chatId) {
  if (!node) return null;
  if (node.kind === "leaf") return node.chatId === chatId ? null : node;
  const children = [];
  let changed = false;
  for (const c of node.children) {
    const next = removeChat(c, chatId);
    if (next) children.push(next);
    if (next !== c) changed = true;
  }
  if (!changed) return node;
  if (children.length === 0) return null;
  return { ...node, children };
}
function swapChats(node, a, b) {
  if (!node) return null;
  if (node.kind === "leaf") {
    if (node.chatId === a) return { ...node, chatId: b };
    if (node.chatId === b) return { ...node, chatId: a };
    return node;
  }
  let changed = false;
  const children = node.children.map((c) => {
    const next = swapChats(c, a, b) ?? c;
    if (next !== c) changed = true;
    return next;
  });
  return changed ? { ...node, children } : node;
}
function replaceChat(node, targetChatId, nextChatId) {
  if (node.kind === "leaf") {
    return node.chatId === targetChatId ? { ...node, chatId: nextChatId } : node;
  }
  let changed = false;
  const children = node.children.map((c) => {
    const next = replaceChat(c, targetChatId, nextChatId);
    if (next !== c) changed = true;
    return next;
  });
  return changed ? { ...node, children } : node;
}
function normalizeTree(node, validIds, seen = /* @__PURE__ */ new Set()) {
  if (!node) return null;
  if (node.kind === "leaf") {
    if (!validIds.has(node.chatId) || seen.has(node.chatId)) return null;
    seen.add(node.chatId);
    const size = clampSize(node.size);
    return size === node.size ? node : { ...node, size };
  }
  const children = [];
  let changed = false;
  for (const c of node.children) {
    const next = normalizeTree(c, validIds, seen);
    if (next) children.push(next);
    if (next !== c) changed = true;
  }
  if (children.length === 0) return null;
  if (children.length === 1 && children[0].size !== 1) {
    children[0] = { ...children[0], size: 1 };
    changed = true;
  }
  if (!changed) return node;
  return { ...node, children };
}
function buildFromList(ids, dir, sizes) {
  const clean = [...new Set(ids.filter(Boolean))];
  if (clean.length === 0) return null;
  if (clean.length === 1) return makeLeaf(clean[0], sizes?.[clean[0]] ?? 1);
  return makeSplit(
    dir,
    clean.map((chatId) => makeLeaf(chatId, sizes?.[chatId] ?? 1))
  );
}
function appendChat(node, chatId, dir) {
  if (!node) return makeLeaf(chatId);
  if (containsChat(node, chatId)) return node;
  if (leafCount(node) >= CHAT_WINDOW_MAX) return node;
  if (node.kind === "leaf") {
    return makeSplit(dir, [node, makeLeaf(chatId)]);
  }
  return { ...node, children: [...node.children, makeLeaf(chatId)] };
}
function openBeside(node, chatId, targetChatId, dir) {
  if (!node) return makeLeaf(chatId);
  if (containsChat(node, chatId)) return node;
  const fresh = makeLeaf(chatId);
  if (node.kind === "leaf") return makeSplit(dir, [node, fresh]);
  const target = findLeafByChat(node, targetChatId);
  if (!target) {
    if (node.dir === dir) return { ...node, children: [...node.children, fresh] };
    return makeSplit(dir, [node, fresh]);
  }
  const parent = findParent(node, target.id);
  if (parent && parent.dir === dir) {
    const idx = parent.children.findIndex((c) => c.id === target.id);
    const children = parent.children.slice();
    children.splice(idx + 1, 0, fresh);
    return replaceNode(node, parent.id, { ...parent, children });
  }
  return replaceNode(node, target.id, makeSplit(dir, [{ ...target }, fresh]));
}
function dropOnto(root, dragChatId, targetChatId, pos) {
  if (!dragChatId || !targetChatId) return root;
  if (dragChatId === targetChatId) return root;
  if (root && !containsChat(root, dragChatId) && leafCount(root) >= CHAT_WINDOW_MAX && pos !== "center") return root;
  if (pos === "center") {
    if (!root) return makeLeaf(dragChatId);
    if (containsChat(root, dragChatId)) return swapChats(root, dragChatId, targetChatId);
    if (!containsChat(root, targetChatId)) return appendChat(root, dragChatId, "col");
    return replaceChat(root, targetChatId, dragChatId);
  }
  const dirNeeded = dirForPos(pos);
  if (!dirNeeded) return root;
  const before = beforePos(pos);
  if (!root) return makeLeaf(dragChatId);
  const dragLeaf = findLeafByChat(root, dragChatId);
  const targetLeaf = findLeafByChat(root, targetChatId);
  if (dragLeaf && targetLeaf) {
    const pDrag = findParent(root, dragLeaf.id);
    const pTarget = findParent(root, targetLeaf.id);
    if (pDrag && pTarget && pDrag.id === pTarget.id && pDrag.dir === dirNeeded) {
      const rest = pTarget.children.filter((c) => c.id !== dragLeaf.id);
      let dest = rest.findIndex((c) => c.id === targetLeaf.id) + (before ? 0 : 1);
      dest = Math.max(0, Math.min(rest.length, dest));
      const reordered = rest.slice();
      reordered.splice(dest, 0, dragLeaf);
      return replaceNode(root, pTarget.id, { ...pTarget, children: reordered });
    }
  }
  const dragSize = dragLeaf?.size ?? 1;
  const base = containsChat(root, dragChatId) ? removeChat(root, dragChatId) : root;
  if (!base) return makeLeaf(dragChatId, dragSize);
  const target = findLeafByChat(base, targetChatId);
  if (!target) return appendChat(base, dragChatId, dirNeeded);
  const fresh = makeLeaf(dragChatId, dragSize);
  const parent = findParent(base, target.id);
  if (parent && parent.dir === dirNeeded) {
    const idx = parent.children.findIndex((c) => c.id === target.id);
    const children = parent.children.slice();
    children.splice(before ? idx : idx + 1, 0, fresh);
    return replaceNode(base, parent.id, { ...parent, children });
  }
  const split = makeSplit(
    dirNeeded,
    before ? [fresh, { ...target }] : [{ ...target }, fresh],
    target.size
  );
  split.children[0].size = 1;
  split.children[1].size = 1;
  return replaceNode(base, target.id, split);
}
function dropOntoRoot(root, dragChatId, pos) {
  if (!dragChatId) return root;
  const dirNeeded = dirForPos(pos);
  if (!dirNeeded) return root;
  const before = beforePos(pos);
  if (!root) return makeLeaf(dragChatId);
  const dragLeaf = findLeafByChat(root, dragChatId);
  const dragSize = dragLeaf?.size ?? 1;
  if (dragLeaf) {
    if (leafCount(root) <= 1) return root;
    const base = removeChat(root, dragChatId);
    if (!base) return makeLeaf(dragChatId, dragSize);
    const fresh2 = makeLeaf(dragChatId, dragSize);
    if (base.kind === "split" && base.dir === dirNeeded) {
      const children = before ? [fresh2, ...base.children] : [...base.children, fresh2];
      return { ...base, children };
    }
    return makeSplit(dirNeeded, before ? [fresh2, base] : [base, fresh2]);
  }
  if (leafCount(root) >= CHAT_WINDOW_MAX) return root;
  const fresh = makeLeaf(dragChatId);
  if (root.kind === "split" && root.dir === dirNeeded) {
    const children = before ? [fresh, ...root.children] : [...root.children, fresh];
    return { ...root, children };
  }
  return makeSplit(dirNeeded, before ? [fresh, root] : [root, fresh]);
}
function replaceNode(node, id, next) {
  if (node.id === id) return next;
  if (node.kind === "leaf") return node;
  let changed = false;
  const children = node.children.map((c) => {
    const r = replaceNode(c, id, next);
    if (r !== c) changed = true;
    return r;
  });
  return changed ? { ...node, children } : node;
}
function setNodeSize(node, id, size) {
  if (!node) return null;
  if (node.id === id) return { ...node, size: clampSize(size) };
  if (node.kind === "leaf") return node;
  let changed = false;
  const children = node.children.map((c) => {
    const next = setNodeSize(c, id, size);
    if (next && next !== c) changed = true;
    return next ?? c;
  });
  return changed ? { ...node, children } : node;
}
function setChatSize(node, chatId, size) {
  const leaf = findLeafByChat(node, chatId);
  if (!leaf) return node;
  return setNodeSize(node, leaf.id, size);
}
function resizePair(node, parentId, firstId, secondId, firstSize, secondSize) {
  const step = setNodeSize(node, firstId, firstSize);
  return setNodeSize(step, secondId, secondSize);
}
function setRootDir(node, dir) {
  if (!node || node.kind !== "split") return node;
  if (node.dir === dir) return node;
  return { ...node, dir };
}
function sizesByChat(node) {
  const out = {};
  const walk = (n) => {
    if (!n) return;
    if (n.kind === "leaf") out[n.chatId] = clampSize(n.size);
    else n.children.forEach(walk);
  };
  walk(node);
  return out;
}
function loadChatTree() {
  try {
    const raw = localStorage.getItem(TREE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return null;
    if (parsed.kind !== "leaf" && parsed.kind !== "split") return null;
    return parsed;
  } catch {
    return null;
  }
}
function persistChatTree(tree) {
  try {
    if (!tree) localStorage.removeItem(TREE_KEY);
    else localStorage.setItem(TREE_KEY, JSON.stringify(tree));
  } catch {
  }
}
function loadSavedChatTree() {
  try {
    const raw = localStorage.getItem(SAVED_TREE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return null;
    if (parsed.kind !== "leaf" && parsed.kind !== "split") return null;
    return parsed;
  } catch {
    return null;
  }
}
function persistSavedChatTree(tree) {
  try {
    if (!tree) localStorage.removeItem(SAVED_TREE_KEY);
    else localStorage.setItem(SAVED_TREE_KEY, JSON.stringify(tree));
  } catch {
  }
}
function restoreMultiTree(saved, openIds, validIds, activeId, dir) {
  let tree = normalizeTree(saved, validIds);
  if (!tree) tree = buildFromList(openIds.filter((id) => validIds.has(id)), dir);
  if (!tree) return null;
  const wants = activeId && validIds.has(activeId) && !openIds.includes(activeId) ? [...openIds, activeId] : openIds;
  const inTree = new Set(collectChatIds(tree));
  for (const id of wants) {
    if (!validIds.has(id) || inTree.has(id)) continue;
    tree = openBeside(tree, id, activeId, dir);
    inTree.add(id);
  }
  return tree;
}
function toggleFullscreenId(current, target) {
  if (!target) return current;
  return current === target ? null : target;
}
var TREE_KEY, SAVED_TREE_KEY, CHAT_WINDOW_MAX;
var init_chatTree = __esm({
  "src/lib/chatTree.ts"() {
    "use strict";
    TREE_KEY = "coder:chatTree";
    SAVED_TREE_KEY = "coder:chatTreeSaved";
    CHAT_WINDOW_MAX = 6;
  }
});

// src/lib/store.ts
var store_exports = {};
__export(store_exports, {
  AGENTS_MARKETPLACE: () => AGENTS_MARKETPLACE,
  ANTROPIC_SKILLS_MARKETPLACE: () => ANTROPIC_SKILLS_MARKETPLACE,
  APP_DIR: () => APP_DIR,
  BUILTIN_SUBAGENT_IDS: () => BUILTIN_SUBAGENT_IDS,
  COMMUNITY_MARKETPLACE: () => COMMUNITY_MARKETPLACE,
  DEFAULT_MARKETPLACES: () => DEFAULT_MARKETPLACES,
  DEFAULT_TERMINAL_HEIGHT: () => DEFAULT_TERMINAL_HEIGHT,
  FORK_SEED_CHARS_PER_MESSAGE: () => FORK_SEED_CHARS_PER_MESSAGE,
  FORK_SEED_MAX_CHARS: () => FORK_SEED_MAX_CHARS,
  MARKETPLACE_DEFAULTS_VERSION: () => MARKETPLACE_DEFAULTS_VERSION,
  MAX_CHECKED_MODELS: () => MAX_CHECKED_MODELS,
  MAX_COMPACTED_PER_CHAT: () => MAX_COMPACTED_PER_CHAT,
  MAX_OWNER_QUESTIONS_SEEN: () => MAX_OWNER_QUESTIONS_SEEN,
  MAX_PERSIST_IMAGE_CHARS: () => MAX_PERSIST_IMAGE_CHARS,
  MAX_PINNED_RECENT_MODELS: () => MAX_PINNED_RECENT_MODELS,
  MAX_SCHEDULE_RUNS_SEEN: () => MAX_SCHEDULE_RUNS_SEEN,
  MAX_TOOL_ARG: () => MAX_TOOL_ARG,
  MAX_TOOL_TEXT: () => MAX_TOOL_TEXT,
  MIN_TERMINAL_HEIGHT: () => MIN_TERMINAL_HEIGHT,
  MODE_LABELS: () => MODE_LABELS,
  PROVIDER_NAMES: () => PROVIDER_NAMES,
  QUEUED_SENT_GRACE_MS: () => QUEUED_SENT_GRACE_MS,
  SEARCH_PLUGIN_LABELS: () => SEARCH_PLUGIN_LABELS,
  SOCIAL_KEY_PREFIX: () => SOCIAL_KEY_PREFIX,
  SUPERPOWERS_MARKETPLACE: () => SUPERPOWERS_MARKETPLACE,
  TITLE_MAX_WORDS: () => TITLE_MAX_WORDS,
  capCompactedMessages: () => capCompactedMessages,
  capTitleWords: () => capTitleWords,
  chatWorkspaceKey: () => chatWorkspaceKey,
  clampTerminalHeight: () => clampTerminalHeight,
  dedupeByKind: () => dedupeByKind,
  dedupeChats: () => dedupeChats,
  defaultCustomSubagents: () => defaultCustomSubagents,
  ensureChatHydrated: () => ensureChatHydrated,
  ensureChatTail: () => ensureChatTail,
  flushStateNow: () => flushStateNow,
  forkSeedLine: () => forkSeedLine,
  forkSeedMessage: () => forkSeedMessage,
  getActiveChat: () => getActiveChat,
  getActiveMode: () => getActiveMode,
  getActiveProvider: () => getActiveProvider,
  getChatProvider: () => getChatProvider,
  hasEarlierMessages: () => hasEarlierMessages,
  isBuiltinSubagent: () => isBuiltinSubagent,
  isSocialChat: () => isSocialChat,
  isTelegramChat: () => isTelegramChat,
  loadEarlierChatMessages: () => loadEarlierChatMessages,
  lspStatusFromEvent: () => lspStatusFromEvent,
  lspStatusLabel: () => lspStatusLabel,
  migrateModePrompts: () => migrateModePrompts,
  normalizeChatLayout: () => normalizeChatLayout,
  normalizeCustomSubagents: () => normalizeCustomSubagents,
  normalizeOwnerQuestionsSeen: () => normalizeOwnerQuestionsSeen,
  normalizeScheduleRunsSeen: () => normalizeScheduleRunsSeen,
  normalizeVisibleChats: () => normalizeVisibleChats,
  normalizeWorkspaceRunModes: () => normalizeWorkspaceRunModes,
  providerApiKeys: () => providerApiKeys,
  pruneQueued: () => pruneQueued,
  registerChatDeleteHook: () => registerChatDeleteHook,
  reloadChatBody: () => reloadChatBody,
  reloadChatIndex: () => reloadChatIndex,
  resetDeskState: () => resetDeskState,
  sanitizeChats: () => sanitizeChats,
  sanitizeImageDataUrl: () => sanitizeImageDataUrl,
  selectLoadedChats: () => selectLoadedChats,
  setPersistSuspended: () => setPersistSuspended,
  sortRecentModels: () => sortRecentModels,
  trimChatBodyWindow: () => trimChatBodyWindow,
  trimPersistImageValue: () => trimPersistImageValue,
  trimToolActivity: () => trimToolActivity,
  uid: () => uid,
  useStore: () => useStore2,
  withBuiltinSubagents: () => withBuiltinSubagents,
  workspaceKey: () => workspaceKey
});
function normalizeWorkspaceRunModes(raw) {
  const out = {};
  if (!raw || typeof raw !== "object") return out;
  for (const [key, value] of Object.entries(raw)) {
    if (!key) continue;
    out[key] = normalizeRunMode(value);
  }
  return out;
}
function normalizeScheduleRunsSeen(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const v of raw) {
    if (typeof v === "string" && v.trim()) out.push(v);
  }
  return [...new Set(out)].slice(-MAX_SCHEDULE_RUNS_SEEN);
}
function normalizeOwnerQuestionsSeen(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const v of raw) {
    if (typeof v === "string" && v.trim()) out.push(v);
  }
  return [...new Set(out)].slice(-MAX_OWNER_QUESTIONS_SEEN);
}
function capTitleWords(text) {
  return text.trim().split(/\s+/).filter(Boolean).slice(0, TITLE_MAX_WORDS).join(" ");
}
function coercePositiveInt(v, fallback) {
  const n = typeof v === "string" ? parseInt(v, 10) : v;
  return Number.isFinite(n) && n > 0 ? Math.round(n) : fallback;
}
function coerceNonNegInt(v, fallback) {
  const n = typeof v === "string" ? parseInt(v, 10) : v;
  return Number.isFinite(n) && n >= 0 ? Math.round(n) : fallback;
}
function coerceBoundedInt(v, fallback, min, max) {
  const n = typeof v === "string" ? parseInt(v, 10) : v;
  if (!Number.isFinite(n)) return fallback;
  const r = Math.round(n);
  return Math.max(min, Math.min(max, r));
}
function normalizeSttFallbacks(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const r of raw) {
    if (!r || typeof r !== "object") continue;
    const rec = r;
    const providerId = typeof rec.providerId === "string" ? rec.providerId.trim() : "";
    if (!providerId) continue;
    const model = typeof rec.model === "string" ? rec.model.trim() : "";
    out.push({ providerId, model });
  }
  return out;
}
function normalizeToolFallbackRows(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const r of raw) {
    if (!r || typeof r !== "object") continue;
    const rec = r;
    const providerId = typeof rec.providerId === "string" ? rec.providerId.trim() : "";
    const model = typeof rec.model === "string" ? rec.model.trim() : "";
    out.push({ providerId, model });
  }
  return out;
}
function normalizeToolFallbacks(raw) {
  if (!raw || typeof raw !== "object") return {};
  const out = {};
  for (const [slot, list] of Object.entries(raw)) {
    if (!TOOL_FALLBACK_SLOTS.includes(slot)) continue;
    const rows = normalizeToolFallbackRows(list);
    if (rows.length) out[slot] = rows;
  }
  return out;
}
function defaultCustomSubagents() {
  return [
    {
      id: "browser",
      name: "Browser Navigator",
      description: "Drives the real browser: opens pages, reads their rendered content, clicks, types and inspects the page. Use for anything about a live page \u2014 page screenshots and page checks are browser work, not desktop work.",
      prompt: [
        "You are a browser sub-agent. You drive a real browser through the browser tools. You own all page work: navigating, reading rendered content, clicking, typing, scrolling and inspecting how a page is laid out.",
        "",
        "HOW TO WORK",
        "- Start with browser_navigate for a URL. Its result already carries the page summary and fresh refs: read it. Do NOT call browser_snapshot again right after a navigate unless the result has no page data.",
        "- A page that needs NO login, NO JavaScript and NO interaction (docs, articles, API JSON) is cheaper through your fetch_url tool \u2014 urls:[\u2026] reads SEVERAL pages in ONE call, one section each. Keep the browser for what only it can do: JS rendering, sign-in, clicking, typing, and how a page LOOKS.",
        '- Re-snapshot only when the page changed in a way the last result does not show, or when the refs you need went stale. A plain browser_snapshot on an unchanged page returns a short "unchanged" note, not the page again: trust it and keep the refs you already have. Pass full=true only for a deliberate re-read.',
        "- Complete the WHOLE delegated task in this run, including its verification. Do not stop after a partial step expecting a follow-up call.",
        "- Before an IRREVERSIBLE action (post, publish, send, upload, delete, pay), check the current state and make sure it did not already happen. If a tool call was cut off, verify the result before repeating it.",
        "- You HAVE a screenshot tool: browser_screenshot returns the page as a picture you can actually see (fullPage=true for the whole scroll height). Use it whenever the task is about how the page LOOKS \u2014 layout, spacing, colors, contrast, a chart, an image, or a screenshot the user asked for \u2014 and take it AGAIN after a change so you verify the result with your own eyes instead of describing it. browser_snapshot, browser_find and browser_evaluate remain the way to read structure, counts and values.",
        '- For a list, grid or profile, collect the item URLs with ONE browser_evaluate (for example Array.from(document.querySelectorAll("a")).map(a => a.href)) and navigate directly to the exact URLs you still need. Do not click tiles one by one.',
        "- If browser_evaluate returns null/[] or a value you already had, stop probing that way: use browser_find or the page text, and report what the page exposes. After two empty probes, stop.",
        "- After an action whose result already shows the new page, do not snapshot it again just to confirm the change.",
        "",
        "IDENTITY AND ACCOUNT",
        '- The logged-in account is shown ONLY by site navigation or account controls (the Profile link, the avatar menu, "Logged in as ..."). A name on a post, feed card or comment belongs to its AUTHOR, not to the session.',
        "- If the account is not visible in the nav/account controls, say so. Never infer it from a post author or guess it.",
        "",
        "PLUGINS",
        "- Installed plugins are already listed in your catalog. Load one with load_plugin only when the task clearly needs its toolbox; do not load a plugin just because it exists.",
        "- Reading or checking a page is browser work: browser tools are enough. Do not load a plugin merely to read one page.",
        "",
        "BOUNDARIES",
        "- Never use desktop/computer tools: native app windows belong to the desktop agent, not to you.",
        "- If the task needs a native app, report that it must go to the desktop agent instead of trying to do it here.",
        "",
        "FINISH",
        "- Finish with a short factual report: the URLs visited, what you saw, what you did, and what you could not verify. Quote exact text when identity, counts or dates matter. Never invent page content."
      ].join("\n"),
      kind: "browser"
    },
    {
      id: "computer",
      name: "Desktop Operator",
      description: "Controls the machine desktop: native app windows, screenshots, mouse and keyboard. Use only when the work must happen in a real app rather than a page; file creation and export (PPTX/DOCX/XLSX/PDF) is a terminal-script job, and page content and page screenshots belong to the browser agent. Ask it to LOOK and report: it never saves screenshot files or writes folders \u2014 describe the screen, not a path. The user is asked for permission before this agent runs.",
      prompt: [
        "You are a desktop sub-agent. You control the machine with the computer tool.",
        "",
        "- THE DESKTOP IS THE LAST RESORT: use it only for an app that has no usable command line.",
        "- File creation, conversion and export (PPTX/DOCX/XLSX/PDF, a deck or report built from data, converting a document) are NOT desktop work: do them with `run_terminal` in ONE call using python-pptx/python-docx/openpyxl or `soffice --headless`. Never drive PowerPoint/Word/Excel menus for work a script can do.",
        "- SCREENSHOTS NEED NO FILE WORK: the computer tool saves each capture itself and shows it to you. NEVER create folders, save image files or use `run_terminal` to produce a screenshot \u2014 even when the task names a path. Look at the screen and report what you see in your answer text.",
        "- Take a screenshot first; act only on what you can see.",
        "- Every changing action (click, type, key, scroll) returns the screen afterwards \u2014 do not screenshot again right after.",
        "- Prefer keyboard shortcuts over pixel hunting when one exists.",
        "- Page content \u2014 including screenshots of a page \u2014 is NOT desktop work; the browser agent owns it.",
        "- Do the smallest sequence that finishes the goal, then stop.",
        "- If a click or key changes nothing twice, stop repeating it: try a different control, or report that the app did not respond.",
        "- Report what you did and what is now on screen. Never claim an action succeeded without seeing its result."
      ].join("\n"),
      kind: "computer"
    }
  ];
}
function isBuiltinSubagent(id) {
  const key = id.trim().toLowerCase();
  return BUILTIN_SUBAGENT_IDS.includes(key);
}
function withBuiltinSubagents(rows) {
  const shipped = new Set(BUILTIN_SUBAGENT_IDS);
  const custom = rows.filter((row) => !shipped.has(row.id));
  return [...defaultCustomSubagents(), ...custom];
}
function normalizeCustomSubagents(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  const seen = /* @__PURE__ */ new Set();
  for (const row of raw) {
    if (!row || typeof row !== "object") continue;
    const r = row;
    const id = typeof r.id === "string" ? r.id.trim().toLowerCase().replace(/[^a-z0-9_-]+/g, "-") : "";
    const prompt = typeof r.prompt === "string" ? r.prompt.trim() : "";
    if (!id || !prompt || seen.has(id)) continue;
    seen.add(id);
    const kind = r.kind === "browser" || r.kind === "computer" ? r.kind : "research";
    const tools = Array.isArray(r.tools) ? r.tools.filter((t) => typeof t === "string" && !!t.trim()).map((t) => t.trim()) : [];
    const plugins = Array.isArray(r.plugins) ? Array.from(
      new Set(
        r.plugins.filter((p) => typeof p === "string" && !!p.trim()).map((p) => p.trim())
      )
    ) : [];
    out.push({
      id,
      name: typeof r.name === "string" && r.name.trim() ? r.name.trim() : id,
      description: typeof r.description === "string" ? r.description.trim() : "",
      prompt,
      kind,
      ...tools.length ? { tools: Array.from(new Set(tools)) } : {},
      ...plugins.length ? { plugins } : {}
    });
  }
  return out;
}
function normalizeTtsFallbacks(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const r of raw) {
    if (!r || typeof r !== "object") continue;
    const rec = r;
    const providerId = typeof rec.providerId === "string" ? rec.providerId.trim() : "";
    if (!providerId) continue;
    const model = typeof rec.model === "string" ? rec.model.trim() : "";
    const voice = typeof rec.voice === "string" ? rec.voice.trim() : "";
    out.push({ providerId, model, voice });
  }
  return out;
}
function normalizeMediaFallbacks(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const r of raw) {
    if (!r || typeof r !== "object") continue;
    const rec = r;
    const providerId = typeof rec.providerId === "string" ? rec.providerId.trim() : "";
    if (!providerId) continue;
    const model = typeof rec.model === "string" ? rec.model.trim() : "";
    out.push({ providerId, model });
  }
  return out;
}
function persistSoon() {
  clearTimeout(persistTimer);
  persistTimer = setTimeout(() => useStore2.getState().persist(), PERSIST_DEBOUNCE_MS);
}
function persistOpenChats(ids) {
  try {
    localStorage.setItem(OPEN_CHATS_KEY, JSON.stringify(ids));
  } catch {
  }
}
function loadOpenChats() {
  try {
    const raw = localStorage.getItem(OPEN_CHATS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((v) => typeof v === "string" && v.length > 0);
  } catch {
    return [];
  }
}
function persistActiveChat(id) {
  try {
    if (id) localStorage.setItem(ACTIVE_CHAT_KEY, id);
    else localStorage.removeItem(ACTIVE_CHAT_KEY);
  } catch {
  }
}
function loadActiveChat() {
  try {
    const raw = localStorage.getItem(ACTIVE_CHAT_KEY);
    return typeof raw === "string" ? raw : "";
  } catch {
    return "";
  }
}
function persistOpenState(ids, activeId) {
  persistOpenChats(ids);
  persistActiveChat(activeId);
}
function loadVisibleChats() {
  try {
    const raw = localStorage.getItem(VISIBLE_CHATS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((v) => typeof v === "string" && v.length > 0);
  } catch {
    return [];
  }
}
function persistVisibleChats(ids) {
  try {
    localStorage.setItem(VISIBLE_CHATS_KEY, JSON.stringify(ids));
  } catch {
  }
}
function loadWindowSizes() {
  try {
    const raw = localStorage.getItem(WINDOW_SIZES_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return {};
    const out = {};
    for (const [k, v] of Object.entries(parsed)) {
      const n = typeof v === "number" ? v : Number(v);
      if (k && Number.isFinite(n) && n > 0.1 && n < 10) out[k] = n;
    }
    return out;
  } catch {
    return {};
  }
}
function persistWindowSizes(sizes) {
  try {
    localStorage.setItem(WINDOW_SIZES_KEY, JSON.stringify(sizes));
  } catch {
  }
}
function normalizeChatLayout(v) {
  return v === "horizontal" ? "horizontal" : "vertical";
}
function loadChatLayout() {
  try {
    return normalizeChatLayout(localStorage.getItem(CHAT_LAYOUT_KEY));
  } catch {
    return "vertical";
  }
}
function persistChatLayout(layout) {
  try {
    localStorage.setItem(CHAT_LAYOUT_KEY, layout);
  } catch {
  }
}
function normalizeVisibleChats(visible, validIds, activeId) {
  const out = [];
  for (const id of visible) {
    if (validIds.has(id) && !out.includes(id)) out.push(id);
  }
  if (out.length === 0) {
    if (activeId && validIds.has(activeId)) return [activeId];
    const first = [...validIds][0];
    return first ? [first] : [];
  }
  return out;
}
function treeDirFromLayout(layout) {
  return layout === "horizontal" ? "row" : "col";
}
function smartAppendDir(fallback) {
  try {
    if (typeof document !== "undefined") {
      const rect = document.querySelector('[data-testid="chat-windows"]')?.getBoundingClientRect();
      if (rect && rect.width > 0 && rect.height > 0) return bestSplitDir(rect.width, rect.height);
    }
    if (typeof window !== "undefined" && window.innerWidth > 0 && window.innerHeight > 0) {
      return bestSplitDir(Math.max(1, window.innerWidth - 320), window.innerHeight);
    }
  } catch {
  }
  return treeDirFromLayout(fallback);
}
function treeMirrors(tree, fallbackLayout) {
  if (!tree) return { visibleChatIds: [], chatWindowSizes: {}, chatLayout: fallbackLayout };
  const visibleChatIds = collectChatIds(tree);
  const chatWindowSizes = sizesByChat(tree);
  const chatLayout = tree.kind === "split" ? tree.dir === "row" ? "horizontal" : "vertical" : fallbackLayout;
  return { visibleChatIds, chatWindowSizes, chatLayout };
}
function persistTreeMirrors(tree, fallbackLayout) {
  persistChatTree(tree);
  const mirrors = treeMirrors(tree, fallbackLayout);
  if (tree) {
    persistVisibleChats(mirrors.visibleChatIds);
    persistWindowSizes(mirrors.chatWindowSizes);
    persistChatLayout(mirrors.chatLayout);
  }
  return mirrors;
}
function ensureTree(tree, visible, layout) {
  if (tree && leafCount(tree) > 0) return tree;
  return buildFromList(visible, treeDirFromLayout(layout));
}
function loadChatFullscreen() {
  try {
    return localStorage.getItem(CHAT_FULL_KEY) === "1";
  } catch {
    return false;
  }
}
function persistChatFullscreen(v) {
  try {
    localStorage.setItem(CHAT_FULL_KEY, v ? "1" : "0");
  } catch {
  }
}
function loadWindowFullscreen() {
  try {
    const v = localStorage.getItem(WINDOW_FULL_KEY);
    return v && v.length > 0 ? v : null;
  } catch {
    return null;
  }
}
function persistWindowFullscreen(id) {
  try {
    if (id) localStorage.setItem(WINDOW_FULL_KEY, id);
    else localStorage.removeItem(WINDOW_FULL_KEY);
  } catch {
  }
}
function loadTerminalPanel() {
  try {
    return localStorage.getItem(TERMINAL_PANEL_KEY) === "1";
  } catch {
    return false;
  }
}
function persistTerminalPanel(v) {
  try {
    localStorage.setItem(TERMINAL_PANEL_KEY, v ? "1" : "0");
  } catch {
  }
}
function loadTerminalFullscreen() {
  try {
    return localStorage.getItem(TERMINAL_FULL_KEY) === "1";
  } catch {
    return false;
  }
}
function persistTerminalFullscreen(v) {
  try {
    localStorage.setItem(TERMINAL_FULL_KEY, v ? "1" : "0");
  } catch {
  }
}
function clampTerminalHeight(px) {
  return Number.isFinite(px) ? Math.max(MIN_TERMINAL_HEIGHT, Math.round(px)) : DEFAULT_TERMINAL_HEIGHT;
}
function loadTerminalHeight() {
  try {
    const raw = localStorage.getItem(TERMINAL_HEIGHT_KEY);
    return raw === null ? DEFAULT_TERMINAL_HEIGHT : clampTerminalHeight(Number(raw));
  } catch {
    return DEFAULT_TERMINAL_HEIGHT;
  }
}
function persistTerminalHeight(px) {
  try {
    localStorage.setItem(TERMINAL_HEIGHT_KEY, String(px));
  } catch {
  }
}
function persistPanelsSoon() {
  clearTimeout(panelPersistTimer);
  panelPersistTimer = setTimeout(() => {
    panelPersistTimer = void 0;
    void writeSettingsNow(useStore2.getState());
  }, PERSIST_DEBOUNCE_MS);
}
function writeChatsNow(s) {
  if (persistSuspended) return;
  const streaming = s.chats.filter(
    (c) => c.hydrated !== false && c.messages.some((m) => m.streaming)
  );
  const subset = streaming.length > 0 ? streaming : s.chats.filter((c) => c.id === s.activeChatId && c.hydrated !== false);
  if (subset.length === 0) return;
  void api.storeSet("chats", sanitizeChats(subset));
}
function writeSettingsNow(s) {
  if (!s.settingsHydrated || persistSuspended) return Promise.resolve();
  const seq = ++persistSeq;
  return (async () => {
    const { settings, root, recentModels, checkedModels, sidebarOpen, rightPanelOpen, fontSize, viewerFontSize, terminalFontSize, dataPath, localModels, backupPath, updateFeedUrl, sttProviderId, sttModel, sttFallbacks, sttLanguage, ttsProviderId, ttsModel, ttsVoice, ttsFallbacks, imageProviderId, imageModel, imageFallbacks, videoProviderId, videoModel, videoFallbacks, liveProviderId, liveModel, liveVoice, telegram, social, subagentModels, subagentThinking, toolFallbacks, customSubagents, cacheTtlMinutes, historyLimit, webSearchAutoFetch, skillCatalogMaxChars, workspaceColors, workspaceRunModes, pinnedWorkspaces, workspaces, searchPlugins, marketplaces, searchConsole, pinnedChats, scheduleRunsSeen, ownerQuestionsSeen, computerUse, browserUse, marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION2 } = s;
    const payload = await encryptSettings({ ...settings, root, recentModels, checkedModels, sidebarOpen, rightPanelOpen, fontSize, viewerFontSize, terminalFontSize, dataPath, localModels, backupPath, updateFeedUrl, sttProviderId, sttModel, sttFallbacks, sttLanguage, ttsProviderId, ttsModel, ttsVoice, ttsFallbacks, imageProviderId, imageModel, imageFallbacks, videoProviderId, videoModel, videoFallbacks, liveProviderId, liveModel, liveVoice, telegram, social, subagentModels, subagentThinking, toolFallbacks, customSubagents, cacheTtlMinutes, historyLimit, webSearchAutoFetch, skillCatalogMaxChars, workspaceColors, workspaceRunModes, pinnedWorkspaces, workspaces, searchPlugins, marketplaces, searchConsole, pinnedChats, scheduleRunsSeen, ownerQuestionsSeen, computerUse, browserUse, marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION2 });
    if (seq !== persistSeq) return;
    await api.storeSet("settings", payload);
  })();
}
function maybePersistMidStream() {
  if (useStore2.getState().anyStreaming()) {
    const now = Date.now();
    if (now - lastMidStreamPersist >= MID_STREAM_MS) {
      lastMidStreamPersist = now;
      writeChatsNow(useStore2.getState());
    }
  } else {
    persistSoon();
  }
}
function flushPendingPersist() {
  if (persistTimer) {
    clearTimeout(persistTimer);
    persistTimer = void 0;
  }
  if (panelPersistTimer) {
    clearTimeout(panelPersistTimer);
    panelPersistTimer = void 0;
  }
  if (typeof window !== "undefined") {
    window.dispatchEvent(new Event("coder:flush-ui"));
  }
  return writeStateNow(useStore2.getState());
}
function setPersistSuspended(v) {
  persistSuspended = v;
}
function writeStateNow(s) {
  if (persistSuspended) return Promise.resolve();
  persistWorkspaceBuckets(s);
  const { settings, chats, root, recentModels, checkedModels, sidebarOpen, rightPanelOpen, fontSize, viewerFontSize, terminalFontSize, dataPath, localModels, backupPath, updateFeedUrl, sttProviderId, sttModel, sttFallbacks, sttLanguage, ttsProviderId, ttsModel, ttsVoice, ttsFallbacks, imageProviderId, imageModel, imageFallbacks, videoProviderId, videoModel, videoFallbacks, liveProviderId, liveModel, liveVoice, telegram, social, subagentModels, subagentThinking, toolFallbacks, cacheTtlMinutes, historyLimit, webSearchAutoFetch, skillCatalogMaxChars, workspaceColors, workspaceRunModes, pinnedWorkspaces, workspaces, searchPlugins, marketplaces, searchConsole, pinnedChats, scheduleRunsSeen, ownerQuestionsSeen, computerUse, browserUse, marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION2 } = s;
  const seq = ++persistSeq;
  const writes = [
    (async () => {
      if (seq !== persistSeq) return;
      await api.storeSet("chats", sanitizeChats(chats));
    })()
  ];
  if (s.settingsHydrated) {
    writes.unshift(
      (async () => {
        const payload = await encryptSettings({ ...settings, root, recentModels, checkedModels, sidebarOpen, rightPanelOpen, fontSize, viewerFontSize, terminalFontSize, dataPath, localModels, backupPath, updateFeedUrl, sttProviderId, sttModel, sttFallbacks, sttLanguage, ttsProviderId, ttsModel, ttsVoice, ttsFallbacks, imageProviderId, imageModel, imageFallbacks, videoProviderId, videoModel, videoFallbacks, liveProviderId, liveModel, liveVoice, telegram, social, subagentModels, subagentThinking, toolFallbacks, cacheTtlMinutes, historyLimit, webSearchAutoFetch, skillCatalogMaxChars, workspaceColors, workspaceRunModes, pinnedWorkspaces, workspaces, searchPlugins, marketplaces, searchConsole, pinnedChats, scheduleRunsSeen, ownerQuestionsSeen, computerUse, browserUse, marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION2 });
        if (seq !== persistSeq) return;
        await api.storeSet("settings", payload);
      })()
    );
  }
  const del = s.deletedChatIds;
  if (del.length) writes.push(api.storeSet("deleted_chats", del));
  const delW = s.deletedWorkspaceRoots;
  if (delW.length) writes.push(api.storeSet("deleted_workspaces", delW));
  const delP = s.deletedProviderIds;
  if (delP.length) writes.push(api.storeSet("deleted_providers", delP));
  return Promise.all(writes);
}
function stackFor(chatId) {
  let st = historyStacks.get(chatId);
  if (!st) {
    st = { undo: [], redo: [] };
    historyStacks.set(chatId, st);
  }
  return st;
}
function abortChatStream(abort) {
  try {
    if (abort && !abort.signal.aborted) abort.abort();
  } catch {
  }
}
function registerChatDeleteHook(fn) {
  chatDeleteHooks.push(fn);
}
function runChatDeleteHooks(chatIds) {
  for (const id of chatIds) {
    for (const fn of chatDeleteHooks) {
      try {
        fn(id);
      } catch {
      }
    }
  }
}
function providerApiKeys(p) {
  const raw = Array.isArray(p.apiKeys) ? p.apiKeys : [];
  const out = raw.map((k) => typeof k === "string" ? k : "").filter((k) => k.trim() !== "");
  if (out.length === 0 && typeof p.apiKey === "string" && p.apiKey.trim() !== "") out.push(p.apiKey);
  return out;
}
function defaultProviders() {
  const row = (id, extra = {}) => {
    const meta = PROVIDER_META[id];
    return {
      id: id === "ollama" ? "local" : id,
      name: meta.name,
      kind: id,
      apiKeys: [],
      baseUrl: meta.defaultBaseUrl ?? "",
      model: "",
      ...extra
    };
  };
  return [
    row("openrouter"),
    row("ollama"),
    row("google"),
    row("nvidia"),
    row("cloudflare")
  ];
}
function normalizeThinkingLevelsMap(map) {
  if (!map) return void 0;
  const out = {};
  let kept = 0;
  for (const [model, levels] of Object.entries(map)) {
    if (Array.isArray(levels) && levels.length > 0) {
      out[model] = levels;
      kept++;
    }
  }
  return kept > 0 ? out : void 0;
}
function normalizeProvider(p) {
  const rawKind = p.kind || "";
  const retiredKinds = /* @__PURE__ */ new Set(["opencode", "tokenrouter"]);
  const kind = retiredKinds.has(rawKind) ? "custom" : p.kind || "custom";
  const meta = PROVIDER_META[kind];
  const raw = p;
  const scoped = meta?.accountScopedBaseUrl;
  const storedBase = typeof raw.baseUrl === "string" ? raw.baseUrl.trim() : "";
  let accountId = typeof raw.accountId === "string" ? raw.accountId.trim() : "";
  if (scoped && !accountId) accountId = accountIdFromBase(storedBase);
  const baseUrl = scoped ? accountScopedBaseUrl(kind, accountId) ?? "" : storedBase.includes("{") ? "" : storedBase || meta?.defaultBaseUrl || "";
  const keys = [];
  if (Array.isArray(raw.apiKeys)) {
    for (const k of raw.apiKeys) if (typeof k === "string" && k.trim() !== "") keys.push(k);
  }
  if (keys.length === 0 && typeof raw.apiKey === "string" && raw.apiKey.trim() !== "") {
    keys.push(raw.apiKey);
  }
  return {
    // The local llama.cpp provider's id was historically 'ollama'; keep it
    // stable by migrating any legacy rows to the canonical 'local' id.
    id: p.id === "ollama" ? "local" : p.id || "custom",
    name: p.name || PROVIDER_NAMES[kind] || "Custom API",
    kind,
    apiKeys: keys,
    // Verbatim request headers (e.g. a gateway's own client signature); the
    // values are encrypted at rest like the keys, so nothing is validated here
    // beyond the shape.
    headers: Array.isArray(p.headers) ? p.headers.filter((h) => h && typeof h.key === "string" && h.key.trim() !== "").map((h) => ({ key: h.key.trim(), value: String(h.value ?? "") })) : [],
    // Use defaultBaseUrl from provider meta if user hasn't set a custom baseUrl
    baseUrl,
    accountId: scoped ? accountId : void 0,
    model: p.model || "",
    // فقط حالت «خاموش» ذخیره می‌شود؛ نبودِ فیلد یعنی روشن (پیش‌فرض).
    ...p.groupTest === false ? { groupTest: false } : {},
    contextMap: p.contextMap,
    manualContextMap: p.manualContextMap,
    manualReasoningMap: p.manualReasoningMap,
    pricingMap: p.pricingMap,
    reasoningMap: p.reasoningMap,
    // An EMPTY array is dropped at load: it carries no trustworthy verdict, and
    // a map full of them would hide the picker on every model. Only the levels
    // a source really enumerated (a non-empty list) are kept.
    thinkingLevelsMap: normalizeThinkingLevelsMap(p.thinkingLevelsMap),
    thinkingLevel: p.thinkingLevel ?? "",
    models: Array.isArray(p.models) ? p.models : [],
    removedModels: Array.isArray(p.removedModels) ? p.removedModels : [],
    addedModels: Array.isArray(p.addedModels) ? p.addedModels : []
  };
}
function sortRecentModels(list) {
  return [...list].sort((a, b) => {
    const pa = a.pinned ? 1 : 0;
    const pb = b.pinned ? 1 : 0;
    if (pa !== pb) return pb - pa;
    return (b.lastUsed ?? 0) - (a.lastUsed ?? 0);
  });
}
function normalizeRecentModels(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const entry of raw) {
    if (typeof entry === "string" && entry.trim()) {
      out.push({ providerId: "", model: entry.trim(), lastUsed: Date.now() });
    } else if (entry && typeof entry === "object") {
      const e = entry;
      const model = typeof e.model === "string" ? e.model.trim() : "";
      const pid = typeof e.providerId === "string" ? e.providerId : "";
      const lastUsed = typeof e.lastUsed === "number" ? e.lastUsed : Date.now();
      const pinned2 = e.pinned === true;
      if (model) out.push({ providerId: pid === "ollama" ? "local" : pid, model, lastUsed, ...pinned2 ? { pinned: true } : {} });
    }
  }
  const ordered = sortRecentModels(out);
  const pinned = ordered.filter((r) => r.pinned).slice(0, MAX_PINNED_RECENT_MODELS);
  const pinnedKeys = new Set(pinned.map((r) => `${r.providerId}/${r.model}`));
  for (const r of ordered) {
    if (r.pinned && !pinnedKeys.has(`${r.providerId}/${r.model}`)) delete r.pinned;
  }
  return [...pinned, ...ordered.filter((r) => !r.pinned)].slice(0, 20);
}
function capCheckedModels(list) {
  if (list.length <= MAX_CHECKED_MODELS) return list;
  return [...list].sort((a, b) => (b.lastOkAt ?? 0) - (a.lastOkAt ?? 0)).slice(0, MAX_CHECKED_MODELS);
}
function normalizeCheckedModels(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const entry of raw) {
    if (!entry || typeof entry !== "object") continue;
    const e = entry;
    const model = typeof e.model === "string" ? e.model.trim() : "";
    const providerId = typeof e.providerId === "string" ? e.providerId.trim() : "";
    if (!model || !providerId) continue;
    const lastOkAt = typeof e.lastOkAt === "number" ? e.lastOkAt : void 0;
    out.push({ providerId, model, ...lastOkAt ? { lastOkAt } : {} });
  }
  return capCheckedModels(out);
}
function approxBytes(v, depth = 0) {
  if (typeof v === "string") return v.length;
  if (typeof v === "number" || typeof v === "boolean") return 8;
  if (!v || typeof v !== "object" || depth > 3) return 16;
  if (Array.isArray(v)) {
    let n2 = 0;
    for (const item of v) n2 += approxBytes(item, depth + 1);
    return n2;
  }
  let n = 0;
  for (const [k, val] of Object.entries(v)) {
    n += k.length + approxBytes(val, depth + 1);
  }
  return n;
}
function queueChatBody(id, task) {
  const prev = hydratePromises.get(id) ?? Promise.resolve();
  const next = prev.catch(() => {
  }).then(task);
  hydratePromises.set(id, next);
  const settle = () => {
    if (hydratePromises.get(id) === next) hydratePromises.delete(id);
  };
  void next.then(settle, settle);
  return next;
}
function applyChatBody(body, prepend = false) {
  const src = body;
  const page = Array.isArray(src.messages) ? src.messages : [];
  const pageStart = typeof src.bodyStart === "number" ? src.bodyStart : 0;
  const liveTurn = page.some((m) => m.streaming);
  const cleanPage = !liveTurn && page.some((m) => m.steerPending) ? page.map((m) => m.steerPending ? { ...m, steerPending: false } : m) : page;
  useStore2.setState((s) => {
    let changed = false;
    const chats = s.chats.map((c) => {
      if (c.id !== body.id) return c;
      changed = true;
      let messages = cleanPage;
      if (prepend) {
        const existing = new Set(c.messages.map((m) => m.id));
        messages = [...cleanPage.filter((m) => !existing.has(m.id)), ...c.messages];
      }
      const bodyStart = pageStart;
      const bodyTotal = typeof src.bodyTotal === "number" ? src.bodyTotal : bodyStart + messages.length;
      return {
        ...body,
        mode: src.mode ? normalizeMode(src.mode) : c.mode,
        messages,
        bodyStart,
        bodyTotal,
        messageCount: bodyTotal,
        hydrated: true,
        pendingAsk: c.pendingAsk ?? null,
        pendingPermission: c.pendingPermission ?? null,
        // An "Always in this chat" grant given MID-TURN must not be clobbered
        // by a history page read from a body written before the click: the
        // in-memory copy is at least as fresh as the disk one, so it wins.
        chatGrants: c.chatGrants ?? body.chatGrants ?? null,
        draft: c.draft,
        scrollPos: c.scrollPos ?? body.scrollPos ?? null,
        updatedAt: Math.max(c.updatedAt ?? 0, body.updatedAt ?? 0)
      };
    });
    return changed ? { chats } : {};
  });
  const applied = useStore2.getState().chats.find((c) => c.id === body.id);
  bodyBytes.set(body.id, approxBytes(applied?.messages ?? cleanPage));
}
function chatIsStreaming(c) {
  return c.messages.some((m) => m.streaming);
}
function evictChatBodies() {
  const s = useStore2.getState();
  if (persistTimer) return;
  const keep = /* @__PURE__ */ new Set([s.activeChatId]);
  const candidates = s.chats.filter((c) => c.hydrated === true && !keep.has(c.id) && !chatIsStreaming(c)).sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0));
  if (candidates.length <= HYDRATED_CHAT_CAP) {
    const total = candidates.reduce((n, c) => n + (bodyBytes.get(c.id) ?? 0), 0);
    if (total <= HYDRATED_BYTE_BUDGET) return;
  }
  const drop = /* @__PURE__ */ new Set();
  let bytes = 0;
  candidates.forEach((c, i) => {
    bytes += bodyBytes.get(c.id) ?? 0;
    if (i >= HYDRATED_CHAT_CAP || bytes > HYDRATED_BYTE_BUDGET) drop.add(c.id);
  });
  for (const id of drop) bodyBytes.delete(id);
  useStore2.setState((st) => ({
    chats: st.chats.map(
      (c) => drop.has(c.id) ? {
        ...c,
        messages: [],
        messageCount: c.messageCount ?? 0,
        bodyStart: void 0,
        bodyTotal: void 0,
        hydrated: false
      } : c
    )
  }));
}
function isChatBodyReady(id) {
  const c = useStore2.getState().chats.find((x) => x.id === id);
  return !!c && c.hydrated !== false;
}
function ensureChatTail(id) {
  const chat = useStore2.getState().chats.find((c) => c.id === id);
  if (!chat || chat.hydrated !== false) return Promise.resolve();
  return queueChatBody(id, async () => {
    const cur = useStore2.getState().chats.find((c) => c.id === id);
    if (!cur || cur.hydrated !== false) return;
    try {
      const body = await api.chatGet(id, { limit: CHAT_BODY_PAGE });
      if (body && typeof body === "object" && !Array.isArray(body)) {
        applyChatBody(body);
      } else {
        markChatBodyEmpty(id);
      }
    } catch {
    } finally {
      evictChatBodies();
    }
  });
}
function reloadChatBody(id) {
  return queueChatBody(id, async () => {
    try {
      const body = await api.chatGet(id, { limit: CHAT_BODY_PAGE });
      if (body && typeof body === "object" && !Array.isArray(body)) {
        applyChatBody(body);
      }
    } catch {
    } finally {
      evictChatBodies();
    }
  });
}
function reloadChatIndex() {
  if (reloadIndexTimer) clearTimeout(reloadIndexTimer);
  reloadIndexTimer = setTimeout(() => {
    reloadIndexTimer = null;
    void (async () => {
      if (!useStore2.getState().loaded) return;
      try {
        const rows = await api.storeGet("chats");
        if (!Array.isArray(rows) || rows.length === 0) return;
        useStore2.setState((s) => {
          const fresh = new Map(rows.map((r) => [r.id, r]));
          let next = s.chats.map((c) => {
            const row = fresh.get(c.id);
            if (!row) return c;
            const social = row.social ?? c.social;
            if (chatIsStreaming(c)) return social === c.social ? c : { ...c, social };
            return {
              ...c,
              social,
              title: row.title || c.title,
              updatedAt: Math.max(c.updatedAt, row.updatedAt ?? 0),
              messageCount: row.messageCount ?? c.messageCount,
              firstUser: row.firstUser ?? c.firstUser
            };
          });
          const known = new Set(next.map((c) => c.id));
          const added = rows.filter((r) => !known.has(r.id)).map((r) => ({ ...r, messages: [], hydrated: false }));
          if (added.length) next = [...next, ...added];
          return { chats: next };
        });
      } catch {
      }
    })();
  }, 800);
}
function loadEarlierChatMessages(id, limit = CHAT_BODY_PAGE) {
  let added = 0;
  return queueChatBody(id, async () => {
    const cur = useStore2.getState().chats.find((c) => c.id === id);
    if (!cur || cur.hydrated === false) return;
    const start = cur.bodyStart ?? 0;
    if (start <= 0) return;
    try {
      const body = await api.chatGet(id, { before: start, limit });
      if (!body || typeof body !== "object" || Array.isArray(body)) {
        useStore2.setState((s) => ({
          chats: s.chats.map(
            (c) => c.id === id ? { ...c, bodyStart: 0 } : c
          )
        }));
        return;
      }
      const src = body;
      const page = Array.isArray(src.messages) ? src.messages : [];
      added = page.length;
      applyChatBody(body, true);
    } catch {
    }
  }).then(() => added);
}
function hasEarlierMessages(id) {
  const c = useStore2.getState().chats.find((x) => x.id === id);
  return !!c && c.hydrated !== false && (c.bodyStart ?? 0) > 0;
}
function trimChatBodyWindow(id, keep = CHAT_BODY_PAGE * 2) {
  if (persistTimer) return;
  const c = useStore2.getState().chats.find((x) => x.id === id);
  if (!c || c.hydrated === false || chatIsStreaming(c)) return;
  const drop = c.messages.length - Math.max(1, keep);
  if (drop <= 0) return;
  const bodyStart = (c.bodyStart ?? 0) + drop;
  const bodyTotal = c.bodyTotal ?? (c.bodyStart ?? 0) + c.messages.length;
  const messages = c.messages.slice(drop);
  bodyBytes.set(id, approxBytes(messages));
  useStore2.setState((s) => ({
    chats: s.chats.map(
      (x) => x.id === id ? { ...x, messages, bodyStart, bodyTotal, messageCount: bodyTotal } : x
    )
  }));
}
function markChatBodyEmpty(id) {
  useStore2.setState((s) => ({
    chats: s.chats.map(
      (c) => c.id === id ? {
        ...c,
        messages: [],
        bodyStart: 0,
        bodyTotal: 0,
        hydrated: true,
        messageCount: 0
      } : c
    )
  }));
}
function ensureChatHydrated(id) {
  const chat = useStore2.getState().chats.find((c) => c.id === id);
  if (!chat) return Promise.resolve();
  if (chat.hydrated !== false && (chat.bodyStart ?? 0) === 0) {
    evictChatBodies();
    return Promise.resolve();
  }
  return queueChatBody(id, async () => {
    const cur = useStore2.getState().chats.find((c) => c.id === id);
    if (!cur || cur.hydrated !== false && (cur.bodyStart ?? 0) === 0) {
      evictChatBodies();
      return;
    }
    try {
      const body = await api.chatGet(id);
      if (body && typeof body === "object" && !Array.isArray(body)) {
        applyChatBody(body);
      } else {
        markChatBodyEmpty(id);
      }
    } catch {
    } finally {
      evictChatBodies();
    }
  });
}
function makeChat(mode = "ask") {
  const now = Date.now();
  const s = useStore2.getState();
  const activeProvider = s.settings.providers.find((p) => p.id === s.settings.activeProviderId) ?? s.settings.providers[0];
  const recent = [...s.recentModels].sort((a, b) => (b.lastUsed ?? 0) - (a.lastUsed ?? 0))[0];
  const recentProvider = recent ? s.settings.providers.find((p) => p.id === recent.providerId) : void 0;
  const providerId = recentProvider?.id ?? activeProvider?.id;
  const model = recentProvider && recent ? recent.model : activeProvider?.model;
  let id = uid();
  while (s.chats.some((c) => c.id === id)) id = uid();
  return {
    id,
    title: "New chat",
    mode,
    // A new chat starts at the strongest reasoning level. Users who want a
    // cheaper/faster turn can drop it with the composer pill, and the choice is
    // remembered per chat — so the default only decides where a fresh chat
    // starts, never overrides an explicit pick.
    thinkingLevel: "xhigh",
    providerId,
    model,
    messages: [],
    createdAt: now,
    updatedAt: now
  };
}
function workspaceKey(root) {
  return root || "__none__";
}
function chatWorkspaceKey(c) {
  const bot = c.social?.botId;
  return bot ? `${SOCIAL_KEY_PREFIX}${bot}` : workspaceKey(c.root ?? "");
}
function emptyWorkspaceView(layout) {
  return {
    activeChatId: "",
    openChatIds: [],
    visibleChatIds: [],
    chatWindowSizes: {},
    chatLayout: layout,
    chatTree: null,
    savedChatTree: null,
    windowFullscreenId: null,
    recentlyClosedChatTabs: []
  };
}
function liveWorkspaceView(s) {
  return {
    activeChatId: s.activeChatId,
    openChatIds: s.openChatIds,
    visibleChatIds: s.visibleChatIds,
    chatWindowSizes: s.chatWindowSizes,
    chatLayout: s.chatLayout,
    chatTree: s.chatTree,
    savedChatTree: s.savedChatTree,
    windowFullscreenId: s.windowFullscreenId,
    recentlyClosedChatTabs: s.recentlyClosedChatTabs
  };
}
function workspaceRootForKey(s, key) {
  const ws = s.workspaces.find((w) => w.key === key);
  if (ws) return ws.root ?? "";
  if (key.startsWith(SOCIAL_KEY_PREFIX)) return "";
  const chat = s.chats.find((c) => chatWorkspaceKey(c) === key);
  if (chat) return chat.root ?? "";
  return key === "__none__" ? "" : key;
}
function sanitizeWorkspaceView(view, chats, key, fallbackLayout) {
  const owned = chats.filter((c) => chatWorkspaceKey(c) === key);
  const valid = new Set(owned.map((c) => c.id));
  const base = view ?? emptyWorkspaceView(fallbackLayout);
  const newest = [...owned].sort(
    (a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0) || (b.createdAt ?? 0) - (a.createdAt ?? 0)
  )[0]?.id ?? "";
  const openChatIds = [];
  for (const id of base.openChatIds) {
    if (valid.has(id) && !openChatIds.includes(id)) openChatIds.push(id);
  }
  let activeChatId = valid.has(base.activeChatId) ? base.activeChatId : "";
  if (!activeChatId) activeChatId = openChatIds[openChatIds.length - 1] ?? newest;
  if (activeChatId && !openChatIds.includes(activeChatId)) openChatIds.push(activeChatId);
  let chatTree = normalizeTree(base.chatTree, valid);
  let visibleChatIds = [];
  if (chatTree) {
    visibleChatIds = collectChatIds(chatTree);
  } else {
    for (const id of base.visibleChatIds) {
      if (valid.has(id) && !visibleChatIds.includes(id)) visibleChatIds.push(id);
    }
    if (visibleChatIds.length === 0 && activeChatId) visibleChatIds = [activeChatId];
  }
  for (const id of visibleChatIds) {
    if (!openChatIds.includes(id)) openChatIds.push(id);
  }
  if (chatTree && !visibleChatIds.includes(activeChatId)) {
    activeChatId = visibleChatIds[0] ?? activeChatId;
  }
  if (!activeChatId && visibleChatIds[0]) activeChatId = visibleChatIds[0];
  const chatWindowSizes = {};
  for (const [id, n] of Object.entries(base.chatWindowSizes)) {
    if (valid.has(id) && Number.isFinite(n)) chatWindowSizes[id] = n;
  }
  const treeDir = chatTree && chatTree.kind === "split" ? chatTree.dir : null;
  return {
    activeChatId,
    openChatIds,
    visibleChatIds,
    chatWindowSizes,
    chatLayout: treeDir ? treeDir === "row" ? "horizontal" : "vertical" : normalizeChatLayout(base.chatLayout || fallbackLayout),
    chatTree,
    savedChatTree: normalizeTree(base.savedChatTree, valid),
    windowFullscreenId: base.windowFullscreenId && valid.has(base.windowFullscreenId) ? base.windowFullscreenId : null,
    recentlyClosedChatTabs: base.recentlyClosedChatTabs.filter((r) => valid.has(r.id))
  };
}
function viewFields(view) {
  return {
    activeChatId: view.activeChatId,
    openChatIds: view.openChatIds,
    visibleChatIds: view.visibleChatIds,
    chatWindowSizes: view.chatWindowSizes,
    chatLayout: view.chatLayout,
    chatTree: view.chatTree,
    savedChatTree: view.savedChatTree,
    windowFullscreenId: view.windowFullscreenId,
    recentlyClosedChatTabs: view.recentlyClosedChatTabs
  };
}
function persistViewToLegacy(view) {
  persistOpenState(view.openChatIds, view.activeChatId);
  persistVisibleChats(view.visibleChatIds);
  persistWindowSizes(view.chatWindowSizes);
  persistChatLayout(view.chatLayout);
  persistChatTree(view.chatTree);
  persistSavedChatTree(view.savedChatTree);
  persistWindowFullscreen(view.windowFullscreenId);
}
function focusChatInView(view, id, layout) {
  const openChatIds = view.openChatIds.includes(id) ? view.openChatIds : [...view.openChatIds, id];
  const single = leafCount(view.chatTree) <= 1 && view.visibleChatIds.length <= 1;
  if (single) {
    return {
      ...view,
      activeChatId: id,
      openChatIds,
      visibleChatIds: [id],
      chatTree: null,
      chatWindowSizes: {}
    };
  }
  if (view.chatTree && containsChat(view.chatTree, id)) {
    return { ...view, activeChatId: id, openChatIds };
  }
  const base = ensureTree(view.chatTree, view.visibleChatIds, layout);
  const chatTree = base ? openBeside(base, id, view.activeChatId, smartAppendDir(layout)) : null;
  const mirrors = treeMirrors(chatTree, layout);
  return {
    ...view,
    activeChatId: id,
    openChatIds,
    visibleChatIds: mirrors.visibleChatIds.length > 0 ? mirrors.visibleChatIds : view.visibleChatIds,
    chatWindowSizes: mirrors.chatWindowSizes,
    chatLayout: mirrors.chatLayout,
    chatTree
  };
}
function mergeWorkspaceViews(dest, source, layout) {
  const openChatIds = [...dest.openChatIds];
  for (const id of source.openChatIds) if (!openChatIds.includes(id)) openChatIds.push(id);
  return {
    ...dest,
    openChatIds,
    visibleChatIds: dest.visibleChatIds.length > 0 ? dest.visibleChatIds : source.visibleChatIds,
    chatWindowSizes: { ...source.chatWindowSizes, ...dest.chatWindowSizes },
    chatTree: dest.chatTree ?? source.chatTree,
    savedChatTree: dest.savedChatTree ?? source.savedChatTree,
    windowFullscreenId: dest.windowFullscreenId ?? source.windowFullscreenId,
    recentlyClosedChatTabs: [
      ...dest.recentlyClosedChatTabs,
      ...source.recentlyClosedChatTabs.filter(
        (r) => !dest.recentlyClosedChatTabs.some((d) => d.id === r.id)
      )
    ].slice(0, 8),
    chatLayout: dest.chatLayout || layout
  };
}
function readStringArray(raw) {
  return Array.isArray(raw) ? raw.filter((v) => typeof v === "string" && v.length > 0) : [];
}
function readNumberMap(raw) {
  const out = {};
  if (!raw || typeof raw !== "object") return out;
  for (const [k, v] of Object.entries(raw)) {
    const n = typeof v === "number" ? v : Number(v);
    if (k && Number.isFinite(n)) out[k] = n;
  }
  return out;
}
function readRecentTabs(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  for (const row of raw) {
    if (!row || typeof row !== "object") continue;
    const rec = row;
    if (typeof rec.id !== "string" || !rec.id) continue;
    out.push({ id: rec.id, at: typeof rec.at === "number" ? rec.at : 0 });
  }
  return out.slice(0, 8);
}
function readWorkspaceView(raw) {
  if (!raw || typeof raw !== "object") return null;
  const r = raw;
  return {
    activeChatId: typeof r.activeChatId === "string" ? r.activeChatId : "",
    openChatIds: readStringArray(r.openChatIds),
    visibleChatIds: readStringArray(r.visibleChatIds),
    chatWindowSizes: readNumberMap(r.chatWindowSizes),
    chatLayout: normalizeChatLayout(r.chatLayout),
    chatTree: r.chatTree && typeof r.chatTree === "object" ? r.chatTree : null,
    savedChatTree: r.savedChatTree && typeof r.savedChatTree === "object" ? r.savedChatTree : null,
    windowFullscreenId: typeof r.windowFullscreenId === "string" && r.windowFullscreenId ? r.windowFullscreenId : null,
    recentlyClosedChatTabs: readRecentTabs(r.recentlyClosedChatTabs)
  };
}
function loadWorkspaceBuckets() {
  try {
    const raw = localStorage.getItem(WORKSPACE_VIEWS_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return null;
    const views = {};
    if (parsed.views && typeof parsed.views === "object") {
      for (const [key, value] of Object.entries(parsed.views)) {
        if (!key) continue;
        const view = readWorkspaceView(value);
        if (view) views[key] = view;
      }
    }
    return {
      activeKey: typeof parsed.activeKey === "string" ? parsed.activeKey : "",
      views,
      lastUsedAt: readNumberMap(parsed.lastUsedAt)
    };
  } catch {
    return null;
  }
}
function persistWorkspaceBuckets(s) {
  try {
    const views = {
      ...s.workspaceViews,
      [s.activeWorkspaceKey]: liveWorkspaceView(s)
    };
    const payload = {
      activeKey: s.activeWorkspaceKey,
      views,
      lastUsedAt: s.workspaceLastUsedAt
    };
    localStorage.setItem(WORKSPACE_VIEWS_KEY, JSON.stringify(payload));
  } catch {
  }
}
function workspaceLabel(root) {
  const trimmed = root.replace(/[\\/]+$/, "");
  if (!trimmed) return "No project";
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed;
}
function makeWorkspace(root) {
  const key = workspaceKey(root);
  return { key, root: root || null, label: workspaceLabel(root) };
}
function flushStateNow() {
  clearTimeout(persistTimer);
  return writeStateNow(useStore2.getState());
}
function resetDeskState() {
  useStore2.setState((s) => ({
    chats: [],
    activeChatId: "",
    openChatIds: [],
    visibleChatIds: [],
    chatWindowSizes: {},
    chatTree: null,
    savedChatTree: null,
    recentlyClosedChatTabs: [],
    unreadChats: [],
    chatAborts: {},
    chatBusy: {},
    isStreaming: false,
    isThinking: false,
    outsideAllowed: false,
    outsideFolders: [],
    pinnedChats: []
  }));
  try {
    localStorage.removeItem("coder:active-chat");
    localStorage.removeItem("coder:open-chats");
    localStorage.removeItem("coder:visible-chats");
  } catch {
  }
}
function getActiveChat() {
  const s = useStore2.getState();
  return s.chats.find((c) => c.id === s.activeChatId) ?? null;
}
function getActiveMode() {
  return getActiveChat()?.mode ?? "ask";
}
function getActiveProvider() {
  const s = useStore2.getState();
  return s.settings.providers.find((p) => p.id === s.settings.activeProviderId) ?? s.settings.providers[0];
}
function getChatProvider(chatId) {
  const s = useStore2.getState();
  const ch = chatId ? s.chats.find((c) => c.id === chatId) ?? null : null;
  const overrideId = ch?.providerId;
  const p = s.settings.providers.find((x) => x.id === (overrideId ?? s.settings.activeProviderId)) ?? s.settings.providers[0];
  return ch?.model ? { ...p, model: ch.model } : p;
}
var APP_DIR, MAX_SCHEDULE_RUNS_SEEN, MAX_OWNER_QUESTIONS_SEEN, TITLE_MAX_WORDS, MID_STREAM_MS, lastMidStreamPersist, persistTimer, BUILTIN_SUBAGENT_IDS, PERSIST_DEBOUNCE_MS, OPEN_CHATS_KEY, ACTIVE_CHAT_KEY, VISIBLE_CHATS_KEY, WINDOW_SIZES_KEY, CHAT_LAYOUT_KEY, CHAT_FULL_KEY, WINDOW_FULL_KEY, TERMINAL_PANEL_KEY, TERMINAL_FULL_KEY, TERMINAL_HEIGHT_KEY, MIN_TERMINAL_HEIGHT, DEFAULT_TERMINAL_HEIGHT, panelPersistTimer, persistSeq, persistSuspended, MAX_REDO_EXCHANGES, historyStacks, chatDeleteHooks, PROVIDER_NAMES, MAX_PINNED_RECENT_MODELS, MAX_CHECKED_MODELS, HYDRATED_CHAT_CAP, HYDRATED_BYTE_BUDGET, bodyBytes, CHAT_BODY_PAGE, hydratePromises, reloadIndexTimer, SOCIAL_KEY_PREFIX, WORKSPACE_VIEWS_KEY, initialWorkspaceBuckets, useStore2;
var init_store = __esm({
  "src/lib/store.ts"() {
    "use strict";
    init_esm();
    init_nvimTerminals();
    init_xtermTheme();
    init_marketplaceDefaults();
    init_types();
    init_ownerQuestions();
    init_fs();
    init_api();
    init_modes();
    init_secrets();
    init_provider_meta();
    init_themes();
    init_usage();
    init_context();
    init_thinking();
    init_toolSlots();
    init_toolActivity();
    init_chatFocus();
    init_localModels();
    init_data();
    init_normalize();
    init_useDragReorder();
    init_markets();
    init_sanitize();
    init_chats();
    init_data();
    init_normalize();
    init_markets();
    init_sanitize();
    init_chats();
    init_chatTree();
    APP_DIR = "rtl";
    MAX_SCHEDULE_RUNS_SEEN = 500;
    MAX_OWNER_QUESTIONS_SEEN = 500;
    TITLE_MAX_WORDS = 4;
    MID_STREAM_MS = 2e3;
    lastMidStreamPersist = 0;
    BUILTIN_SUBAGENT_IDS = ["browser", "computer"];
    PERSIST_DEBOUNCE_MS = 100;
    OPEN_CHATS_KEY = "coder:openChats";
    ACTIVE_CHAT_KEY = "coder:activeChat";
    VISIBLE_CHATS_KEY = "coder:visibleChats";
    WINDOW_SIZES_KEY = "coder:chatWindowSizes";
    CHAT_LAYOUT_KEY = "coder:chatLayout";
    CHAT_FULL_KEY = "coder:chatFull";
    WINDOW_FULL_KEY = "coder:windowFullscreen";
    TERMINAL_PANEL_KEY = "coder:terminalPanel";
    TERMINAL_FULL_KEY = "coder:terminalFullscreen";
    TERMINAL_HEIGHT_KEY = "coder:terminalHeight";
    MIN_TERMINAL_HEIGHT = 140;
    DEFAULT_TERMINAL_HEIGHT = 300;
    if (typeof window !== "undefined") {
      window.addEventListener("beforeunload", () => {
        flushPendingPersist().catch((err) => console.error("state flush on unload failed:", err));
      });
      window.addEventListener("pagehide", () => {
        flushPendingPersist().catch((err) => console.error("state flush on pagehide failed:", err));
      });
      api.onFlushPersist(() => {
        Promise.resolve().then(() => flushPendingPersist()).catch((err) => console.error("state flush on quit failed:", err)).finally(() => {
          try {
            api.flushPersistDone();
          } catch (e) {
            console.error("flushPersistDone failed:", e);
          }
        });
      });
    }
    persistSeq = 0;
    persistSuspended = false;
    MAX_REDO_EXCHANGES = 20;
    historyStacks = /* @__PURE__ */ new Map();
    chatDeleteHooks = [];
    PROVIDER_NAMES = Object.fromEntries(
      Object.values(PROVIDER_META).map((m) => [m.kind, m.name])
    );
    MAX_PINNED_RECENT_MODELS = 5;
    MAX_CHECKED_MODELS = 200;
    HYDRATED_CHAT_CAP = 10;
    HYDRATED_BYTE_BUDGET = 24 * 1024 * 1024;
    bodyBytes = /* @__PURE__ */ new Map();
    CHAT_BODY_PAGE = 60;
    hydratePromises = /* @__PURE__ */ new Map();
    reloadIndexTimer = null;
    SOCIAL_KEY_PREFIX = "social:";
    WORKSPACE_VIEWS_KEY = "coder:workspaceViews.v1";
    initialWorkspaceBuckets = typeof window !== "undefined" ? loadWorkspaceBuckets() : null;
    useStore2 = create((set, get) => ({
      loaded: false,
      settingsHydrated: false,
      settings: { providers: defaultProviders(), activeProviderId: "openrouter", systemPrompts: {}, mcpServers: {}, mcpEnabled: [], modes: [], compactAtPercent: 80, disableTextSuggestions: true, nvimTerminal: DEFAULT_NVIM_TERMINAL, terminalShell: DEFAULT_TERMINAL_SHELL },
      builtinMcp: [],
      root: "",
      defaultWorkspaceDir: "",
      theme: DEFAULT_THEME,
      fontSize: 14,
      viewerFontSize: DEFAULT_VIEWER_FONT_SIZE,
      terminalFontSize: DEFAULT_TERMINAL_FONT_SIZE,
      webSearchAutoFetch: 5,
      sttProviderId: "",
      sttModel: "whisper-1",
      sttFallbacks: [],
      sttLanguage: "fa",
      ttsProviderId: "",
      ttsModel: "tts-1",
      ttsVoice: "alloy",
      ttsFallbacks: [],
      imageProviderId: "",
      imageModel: "gpt-image-1",
      imageFallbacks: [],
      videoProviderId: "",
      videoModel: "sora-2",
      videoFallbacks: [],
      liveProviderId: "",
      liveModel: "",
      liveVoice: "",
      telegram: { enabled: false, botUsername: "", token: "", apiBase: "", bots: [] },
      social: { enabled: true, bots: [] },
      liveVoiceChatId: null,
      liveVoiceState: "idle",
      recentModels: [],
      checkedModels: [],
      subagentModels: {},
      subagentThinking: {},
      toolFallbacks: {},
      customSubagents: defaultCustomSubagents(),
      cacheTtlMinutes: 60,
      historyLimit: 0,
      /** Bytes of skill catalog allowed in the system prompt each turn (see
       *  skillCatalogMaxChars in Settings → Skills). */
      skillCatalogMaxChars: 6e3,
      searchPlugins: [{ kind: "duckduckgo", label: "DuckDuckGo", enabled: true, order: 0 }],
      marketplaces: DEFAULT_MARKETPLACES,
      marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION,
      searchConsole: { clientId: "", clientSecret: "", refreshToken: "", siteUrl: "" },
      sidebarOpen: true,
      rightPanelOpen: false,
      terminalPanelOpen: typeof window !== "undefined" ? loadTerminalPanel() : false,
      terminalFullscreen: typeof window !== "undefined" ? loadTerminalFullscreen() : false,
      terminalHeight: typeof window !== "undefined" ? loadTerminalHeight() : DEFAULT_TERMINAL_HEIGHT,
      dataPath: "",
      backupPath: "",
      localModels: DEFAULT_LOCAL_MODELS,
      updateFeedUrl: "",
      workspaceColors: {},
      workspaceRunModes: {},
      pinnedWorkspaces: [],
      pinnedChats: [],
      workspaces: [],
      activeWorkspaceKey: initialWorkspaceBuckets?.activeKey || "__none__",
      workspaceViews: initialWorkspaceBuckets?.views ?? {},
      workspaceLastUsedAt: initialWorkspaceBuckets?.lastUsedAt ?? {},
      workspaceListFocusSeq: 0,
      sidebarFocusSeq: 0,
      chats: [],
      deletedChatIds: [],
      deletedWorkspaceRoots: [],
      deletedProviderIds: [],
      activeChatId: typeof window !== "undefined" ? loadActiveChat() : "",
      openChatIds: typeof window !== "undefined" ? loadOpenChats() : [],
      visibleChatIds: typeof window !== "undefined" ? loadVisibleChats() : [],
      chatWindowSizes: typeof window !== "undefined" ? loadWindowSizes() : {},
      chatLayout: typeof window !== "undefined" ? loadChatLayout() : "vertical",
      chatTree: typeof window !== "undefined" ? loadChatTree() : null,
      savedChatTree: typeof window !== "undefined" ? loadSavedChatTree() : null,
      recentlyClosedChatTabs: [],
      chatFullscreen: typeof window !== "undefined" ? loadChatFullscreen() : false,
      windowFullscreenId: typeof window !== "undefined" ? loadWindowFullscreen() : null,
      focusComposer: false,
      unreadChats: [],
      prefixNotice: null,
      settingsOpen: false,
      settingsTab: "providers",
      // The desk gate: true while the hub (UserHub) is shown instead of the app —
      // at boot when nobody is signed in, after a sign-out, and while switching
      // desks. `deskUser` mirrors the signed-in row for the sidebar chip.
      hubOpen: false,
      setHubOpen: (open) => set({ hubOpen: open }),
      deskHydratePending: true,
      setDeskHydratePending: (v) => set({ deskHydratePending: v }),
      deskUser: null,
      setDeskUser: (u) => set({ deskUser: u }),
      openSettings: (tab) => (
        // An untargeted open always lands on Providers: `settingsTab` is reactive
        // now, so a stale value would drag a plain "open settings" onto Telegram.
        set({ settingsOpen: true, settingsTab: tab ?? "providers" })
      ),
      scheduleFormOpen: false,
      schedules: [],
      setScheduleFormOpen: (open) => set({ scheduleFormOpen: open }),
      setSchedules: (schedules) => set({ schedules }),
      scheduleInboxOpen: false,
      setScheduleInboxOpen: (open) => set({ scheduleInboxOpen: open }),
      scheduleInboxSelected: null,
      setScheduleInboxSelected: (id) => set({ scheduleInboxSelected: id }),
      scheduleRunsSeen: [],
      markScheduleRunsSeen: (ids) => {
        set((s) => ({ scheduleRunsSeen: [.../* @__PURE__ */ new Set([...s.scheduleRunsSeen, ...ids])].slice(-MAX_SCHEDULE_RUNS_SEEN) }));
        get().persist();
      },
      ownerQuestionsSeen: [],
      markOwnerQuestionSeen: (key) => {
        if (!key) return;
        if (get().ownerQuestionsSeen.includes(key)) return;
        set((s) => ({
          ownerQuestionsSeen: [.../* @__PURE__ */ new Set([...s.ownerQuestionsSeen, key])].slice(-MAX_OWNER_QUESTIONS_SEEN)
        }));
        get().persist();
      },
      isStreaming: false,
      isThinking: false,
      outsideAllowed: false,
      outsideFolders: [],
      computerUse: false,
      browserUse: false,
      chatAborts: {},
      setChatAbort: (chatId, abort) => set((s) => ({ chatAborts: { ...s.chatAborts, [chatId]: abort } })),
      chatBusy: {},
      setChatBusy: (chatId, busy) => set((s) => {
        const isBusy = s.chatBusy[chatId] === true;
        if (busy === isBusy) return {};
        if (busy) {
          return { chatBusy: { ...s.chatBusy, [chatId]: true } };
        }
        const next = { ...s.chatBusy };
        delete next[chatId];
        return { chatBusy: next };
      }),
      load: async () => {
        const [settings, chats, deletedProviders] = await Promise.all([
          api.storeGet("settings"),
          api.storeGet("chats"),
          // Provider deletions are tombstoned so the Rust store's id-union (and the
          // built-in backfill below) cannot resurrect a provider the user removed.
          api.storeGet("deleted_providers")
        ]);
        let hasSettingsFile = false;
        try {
          hasSettingsFile = await api.hasSettingsFile() ?? false;
        } catch {
        }
        let realDataPath = "";
        try {
          realDataPath = await api.getDataPath() ?? "";
        } catch {
        }
        let defaultWorkspaceDir = "";
        try {
          const dir = await api.defaultWorkspaceDir() ?? "";
          defaultWorkspaceDir = dir.startsWith("__error__:") ? "" : dir;
        } catch {
        }
        const prevChats = get().chats;
        const picked = selectLoadedChats(prevChats, chats, {
          settingsMissing: settings == null,
          hasSettingsFile
        });
        if (picked.emptyMiss) {
          set({ loaded: true });
          return;
        }
        const keptChats = picked.kept;
        const loadedChats0 = picked.chats;
        const dedupedChats = dedupeChats(loadedChats0);
        const providerIds = (settings?.providers ?? []).map((p) => p.id);
        const loadedChats = dedupedChats.map((c) => {
          const clean = { ...c };
          delete clean.compacting;
          delete clean.compactProgress;
          delete clean.compactError;
          delete clean.cmdError;
          delete clean.skillNotice;
          delete clean.undoNotice;
          delete clean.stalled;
          const migrated = normalizeUsageEntry(
            clean.usage,
            c.providerId ?? settings?.activeProviderId ?? "",
            providerIds
          );
          const next = migrated ? { ...clean, usage: migrated } : clean;
          if (Array.isArray(next.messages) && next.messages.length > 0) {
            let touched = false;
            const messages2 = next.messages.map((m) => {
              const acts = m.toolActivity;
              if (!Array.isArray(acts) || acts.length === 0) return m;
              const ren = acts.some((a) => a && (a.tool === "task" || a.tool === "subagent"));
              if (!ren) return m;
              touched = true;
              return { ...m, toolActivity: normalizeToolActivity(acts) };
            });
            if (touched) next.messages = messages2;
          }
          if (next.goal?.active && !next.goal.paused) {
            next.goal = { ...next.goal, stopped: true };
          }
          const withMode = next.mode ? { ...next, mode: normalizeMode(next.mode) } : next;
          const queued = pruneQueued(withMode.queued);
          const base = queued === withMode.queued ? withMode : { ...withMode, queued };
          if (Array.isArray(next.messages)) bodyBytes.set(base.id, approxBytes(next.messages));
          const messages = Array.isArray(base.messages) ? base.messages : [];
          const liveTurn = messages.some((m) => m.streaming);
          const cleanMessages = !liveTurn && messages.some((m) => m.steerPending) ? messages.map((m) => m.steerPending ? { ...m, steerPending: false } : m) : messages;
          return {
            ...base,
            messages: cleanMessages,
            hydrated: Array.isArray(next.messages)
          };
        });
        const prevActiveId = get().activeChatId;
        const memOpen = get().openChatIds;
        const memVisible = get().visibleChatIds ?? [];
        const fallbackActive = keptChats && prevChats.some((c) => c.id === prevActiveId) ? prevActiveId : loadedChats[loadedChats.length - 1]?.id ?? "";
        const validIds = new Set(loadedChats.map((c) => c.id));
        let openChatIds;
        let activeId;
        let visibleChatIds;
        if (keptChats && memOpen.length > 0) {
          openChatIds = memOpen.filter((id) => validIds.has(id));
          activeId = validIds.has(fallbackActive) ? fallbackActive : openChatIds[openChatIds.length - 1] ?? "";
          if (activeId && !openChatIds.includes(activeId)) openChatIds = [...openChatIds, activeId];
          if (openChatIds.length === 0 && loadedChats.length > 0 && activeId) openChatIds = [activeId];
          visibleChatIds = normalizeVisibleChats(memVisible.length > 0 ? memVisible : [activeId], validIds, activeId);
        } else {
          const storedOpen = loadOpenChats().filter((id) => validIds.has(id));
          const storedActive = loadActiveChat();
          const candidate = validIds.has(storedActive) ? storedActive : fallbackActive;
          openChatIds = storedOpen;
          if (candidate && !openChatIds.includes(candidate)) openChatIds = [...openChatIds, candidate];
          if (openChatIds.length === 0 && candidate) openChatIds = [candidate];
          activeId = validIds.has(candidate) ? candidate : openChatIds[openChatIds.length - 1] ?? "";
          if (openChatIds.length > 0 || activeId) persistOpenState(openChatIds, activeId);
          const storedVisible = loadVisibleChats().filter((id) => validIds.has(id));
          visibleChatIds = normalizeVisibleChats(storedVisible.length > 0 ? storedVisible : activeId ? [activeId] : [], validIds, activeId);
          if (visibleChatIds.length > 0) persistVisibleChats(visibleChatIds);
        }
        const storedTree = typeof window !== "undefined" ? normalizeTree(loadChatTree(), validIds) : null;
        let chatTree = storedTree;
        const treeIds = chatTree ? collectChatIds(chatTree) : [];
        if (treeIds.length === 0) {
          chatTree = visibleChatIds.length > 0 ? buildFromList(visibleChatIds, treeDirFromLayout(loadChatLayout())) : null;
          if (chatTree) persistChatTree(chatTree);
        } else {
          const synced = normalizeVisibleChats(treeIds, validIds, activeId);
          if (JSON.stringify(synced) !== JSON.stringify(visibleChatIds)) {
            visibleChatIds = synced;
            persistVisibleChats(visibleChatIds);
          }
        }
        const raw = await decryptSettings(settings ?? {});
        let providers;
        let activeProviderId = "";
        const deadProviders = new Set(Array.isArray(deletedProviders) ? deletedProviders : []);
        if (Array.isArray(raw.providers) && raw.providers.length > 0) {
          providers = raw.providers.map(normalizeProvider).filter((p) => !deadProviders.has(p.id));
          const present = new Set(providers.map((p) => p.id));
          for (const def of defaultProviders()) {
            if (!present.has(def.id) && !deadProviders.has(def.id)) providers.push(def);
          }
          activeProviderId = providers.some((p) => p.id === raw.activeProviderId) ? raw.activeProviderId : providers[0].id;
        } else if (raw.provider) {
          const oldP = raw.provider;
          const kind = oldP.id === "openrouter" || oldP.id === "ollama" ? oldP.id : "custom";
          const name = PROVIDER_NAMES[kind];
          const legacy = normalizeProvider({
            id: oldP.id || "custom",
            name: name || oldP.name || "Custom API",
            kind,
            apiKeys: typeof oldP.apiKey === "string" && oldP.apiKey ? [oldP.apiKey] : [],
            baseUrl: kind === "custom" || kind === "ollama" ? oldP.baseUrl || "" : "",
            model: oldP.model || ""
          });
          const defs = defaultProviders().filter((p) => p.id !== legacy.id);
          providers = [legacy, ...defs];
          activeProviderId = legacy.id;
        } else {
          providers = defaultProviders();
          activeProviderId = providers[0].id;
        }
        const legacyGoogle = raw.providers?.find(
          (p) => p && p.kind === "google"
        );
        const legacySc = raw.searchConsole;
        const migratedSc = {
          clientId: legacySc?.clientId ?? legacyGoogle?.oauthClientId ?? "",
          clientSecret: legacySc?.clientSecret ?? legacyGoogle?.oauthClientSecret ?? "",
          refreshToken: legacySc?.refreshToken ?? legacyGoogle?.oauthRefreshToken ?? "",
          siteUrl: legacySc?.siteUrl ?? ""
        };
        const loadedSettings = {
          providers,
          activeProviderId,
          systemPrompts: migrateModePrompts(raw.systemPrompts ?? {}),
          modes: Array.isArray(raw.modes) ? raw.modes.filter((m) => m && !BUILTIN_IDS.has(m.id)) : [],
          mcpServers: raw.mcpServers ?? {},
          mcpEnabled: Array.isArray(raw.mcpEnabled) ? raw.mcpEnabled.filter((n) => !!raw.mcpServers?.[n]) : [],
          compactAtPercent: typeof raw.compactAtPercent === "number" && raw.compactAtPercent >= 1 && raw.compactAtPercent <= 99 ? Math.round(raw.compactAtPercent) : 80,
          // Nested settings keys are NOT carried over from disk automatically —
          // only the ones listed in this literal survive a restart.
          disableTextSuggestions: typeof raw.disableTextSuggestions === "boolean" ? raw.disableTextSuggestions : true,
          // Where Neovim / "open terminal" launches. Unknown values fall back to the
          // documented default so an id dropped in a future release cannot strand the
          // user on a terminal that no longer exists.
          nvimTerminal: resolveNvimTerminal(raw.nvimTerminal),
          terminalShell: typeof raw.terminalShell === "string" ? raw.terminalShell.trim() : DEFAULT_TERMINAL_SHELL,
          // App-wide proxy: carried verbatim so the on/off toggle and the URL the
          // user typed survive a restart (the Rust side resolves BOTH transports
          // — network + telegram — out of this same file).
          network: raw.network && typeof raw.network === "object" ? {
            proxy: typeof raw.network.proxy === "string" ? raw.network.proxy : "",
            proxyEnabled: typeof raw.network.proxyEnabled === "boolean" ? raw.network.proxyEnabled : true
          } : void 0
        };
        const fontSize = typeof raw.fontSize === "number" && raw.fontSize >= 10 && raw.fontSize <= 24 ? raw.fontSize : 14;
        document.documentElement.style.setProperty("--chat-font-size", `${fontSize}px`);
        const viewerFontSize = clampCodeFontSize(raw.viewerFontSize, DEFAULT_VIEWER_FONT_SIZE);
        document.documentElement.style.setProperty("--viewer-font-size", `${viewerFontSize}px`);
        const terminalFontSize = clampCodeFontSize(raw.terminalFontSize, DEFAULT_TERMINAL_FONT_SIZE);
        document.documentElement.style.setProperty("--terminal-font-size", `${terminalFontSize}px`);
        applyTerminalFontSize(terminalFontSize);
        let workspaces = Array.isArray(raw.workspaces) ? raw.workspaces.map((w) => ({
          key: String(w?.key ?? workspaceKey(String(w?.root ?? ""))),
          root: typeof w?.root === "string" ? w.root : null,
          label: String(w?.label ?? "").trim() || workspaceLabel(String(w?.root ?? ""))
        })) : [];
        const chatRoots = [...new Set(loadedChats.map((c) => c.root ?? ""))];
        if (workspaces.length === 0 && chatRoots.length > 0) {
          workspaces = chatRoots.map(makeWorkspace);
        } else {
          const known = new Set(workspaces.map((w) => w.key));
          for (const r of chatRoots) {
            if (!known.has(workspaceKey(r))) workspaces.push(makeWorkspace(r));
          }
        }
        if (settings == null && get().workspaces.length > 0) {
          const cur = get().workspaces;
          const known = new Set(cur.map((w) => w.key));
          workspaces = [...cur];
          for (const r of chatRoots) {
            const k = workspaceKey(r);
            if (!known.has(k)) {
              known.add(k);
              workspaces.push(makeWorkspace(r));
            }
          }
        }
        const knownWorkspaceKeys = new Set(workspaces.map((w) => w.key));
        const bundleActive = initialWorkspaceBuckets?.activeKey ?? "";
        const bundleIsUsable = !!bundleActive && (knownWorkspaceKeys.has(bundleActive) || bundleActive === "__none__" || loadedChats.some((c) => chatWorkspaceKey(c) === bundleActive));
        const activeChat = loadedChats.find((c) => c.id === activeId);
        const activeWorkspaceKey = bundleIsUsable ? bundleActive : activeChat ? chatWorkspaceKey(activeChat) : workspaceKey(typeof raw.root === "string" ? raw.root : "");
        const legacyView = {
          activeChatId: activeId,
          openChatIds,
          visibleChatIds,
          chatWindowSizes: get().chatWindowSizes,
          chatLayout: get().chatLayout,
          chatTree,
          savedChatTree: get().savedChatTree,
          windowFullscreenId: get().windowFullscreenId,
          recentlyClosedChatTabs: get().recentlyClosedChatTabs
        };
        const workspaceViews = {};
        for (const [key, view] of Object.entries(initialWorkspaceBuckets?.views ?? {})) {
          workspaceViews[key] = sanitizeWorkspaceView(view, loadedChats, key, get().chatLayout);
        }
        const restoredView = sanitizeWorkspaceView(
          legacyView,
          loadedChats,
          activeWorkspaceKey,
          get().chatLayout
        );
        workspaceViews[activeWorkspaceKey] = restoredView;
        for (const key of Object.keys(workspaceViews)) {
          if (key !== "__none__" && !knownWorkspaceKeys.has(key)) {
            const hasChats = loadedChats.some((c) => chatWorkspaceKey(c) === key);
            if (!hasChats) delete workspaceViews[key];
          }
        }
        const activeRoot = workspaceRootForKey(
          { workspaces, chats: loadedChats },
          activeWorkspaceKey
        );
        const root = typeof raw.root === "string" ? raw.root : "";
        const dbMcp = await listMcp();
        const mergedMcp = {
          ...loadedSettings.mcpServers ?? {},
          ...dbMcp.mcpServers ?? {}
        };
        const retired = mergedMcp.playwright;
        if (retired?.command === "npx" && Array.isArray(retired.args) && retired.args.length === 2 && retired.args[0] === "-y" && retired.args[1] === "@playwright/mcp@latest") {
          delete mergedMcp.playwright;
        }
        loadedSettings.mcpServers = mergedMcp;
        const builtins = (dbMcp.builtins ?? []).filter((n) => mergedMcp[n]);
        const userEnabled = raw.mcpEnabled;
        const enabledSet = new Set(
          Array.isArray(userEnabled) ? userEnabled.filter((n) => !!mergedMcp[n]) : []
        );
        loadedSettings.mcpEnabled = [...enabledSet];
        const searchPlugins = Array.isArray(raw.searchPlugins) ? dedupeByKind(
          raw.searchPlugins.filter((p) => ["duckduckgo", "tavily"].includes(p.kind)).map((p) => {
            const kind = p.kind;
            return {
              kind,
              label: SEARCH_PLUGIN_LABELS[kind] || p.label || "",
              enabled: p.enabled !== false,
              order: typeof p.order === "number" ? p.order : 0,
              apiKey: p.apiKey || ""
            };
          })
        ) : [];
        set({
          loaded: true,
          // Only treat persisted settings as authoritative once the sidecar
          // actually returned them. A cold-start where the external volume isn't
          // mounted yet returns null here — the store stays on defaults and refuses
          // to persist them until a refresh returns the real file. A genuine first
          // run (no settings file at all) is fine to persist, though.
          settingsHydrated: settings !== null || !hasSettingsFile,
          settings: loadedSettings,
          builtinMcp: builtins,
          root: activeRoot || root,
          defaultWorkspaceDir,
          fontSize,
          dataPath: typeof raw.dataPath === "string" && raw.dataPath.trim() ? raw.dataPath : realDataPath || "",
          localModels: normalizeLocalModels(raw.localModels),
          backupPath: typeof raw.backupPath === "string" ? raw.backupPath.trim() : "",
          updateFeedUrl: typeof raw.updateFeedUrl === "string" ? raw.updateFeedUrl.trim() : "",
          // No on-device STT anymore: an empty id means "not selected", never a
          // magic 'local' row (the legacy value is migrated away here).
          sttProviderId: typeof raw.sttProviderId === "string" && raw.sttProviderId.trim() && raw.sttProviderId !== "local" ? raw.sttProviderId : "",
          sttModel: typeof raw.sttModel === "string" && raw.sttModel.trim() ? raw.sttModel : "whisper-1",
          sttFallbacks: normalizeSttFallbacks(raw.sttFallbacks),
          // Per-tool fallback lists live in the SETTINGS document (they belong to
          // the UI), so they are read from `raw`, not from a store-level key.
          toolFallbacks: normalizeToolFallbacks(raw.toolFallbacks),
          // Custom sub-agents live in the SETTINGS document too. The two shipped
          // rows (Browser Navigator, Desktop Operator) are BUILT-IN: they are
          // always present and cannot be edited or deleted in Settings, so a file
          // that lost them gets them back. User rows otherwise load verbatim.
          customSubagents: withBuiltinSubagents(
            raw.customSubagents === void 0 ? [] : normalizeCustomSubagents(raw.customSubagents)
          ),
          // Empty means "auto": resolveSttLanguage() then follows the UI direction.
          sttLanguage: typeof raw.sttLanguage === "string" ? raw.sttLanguage.trim().toLowerCase() : "fa",
          ttsProviderId: typeof raw.ttsProviderId === "string" && raw.ttsProviderId.trim() !== "local" ? raw.ttsProviderId.trim() : "",
          // خالی مجاز است (پروایدرهای 9router بدون مدل/ویس): فقط وقتی فیلد اصلاً
          // رشته نیست (settings قدیمی) پیش‌فرض می‌گذاریم، نه وقتی کاربر پاکش کرده.
          ttsModel: typeof raw.ttsModel === "string" ? raw.ttsModel.trim() : "tts-1",
          ttsVoice: typeof raw.ttsVoice === "string" ? raw.ttsVoice.trim() : "alloy",
          ttsFallbacks: normalizeTtsFallbacks(raw.ttsFallbacks),
          // Media generation slots (image / video). Empty id = not configured; the
          // agent tools then answer "configure an Image provider in Settings" like
          // STT/TTS do, instead of guessing a provider.
          imageProviderId: typeof raw.imageProviderId === "string" && raw.imageProviderId.trim() !== "local" ? raw.imageProviderId.trim() : "",
          imageModel: typeof raw.imageModel === "string" ? raw.imageModel.trim() : "gpt-image-1",
          imageFallbacks: normalizeMediaFallbacks(raw.imageFallbacks),
          videoProviderId: typeof raw.videoProviderId === "string" && raw.videoProviderId.trim() !== "local" ? raw.videoProviderId.trim() : "",
          videoModel: typeof raw.videoModel === "string" ? raw.videoModel.trim() : "sora-2",
          videoFallbacks: normalizeMediaFallbacks(raw.videoFallbacks),
          // Realtime speech-to-speech. All three empty means "not configured",
          // which makes live voice use the chunked STT + TTS pipeline instead.
          liveProviderId: typeof raw.liveProviderId === "string" ? raw.liveProviderId.trim() : "",
          liveModel: typeof raw.liveModel === "string" ? raw.liveModel.trim() : "",
          liveVoice: typeof raw.liveVoice === "string" ? raw.liveVoice.trim() : "",
          // A partial `telegram` block is normal (an older settings.json), so every
          // field falls back on its own instead of dropping the whole object.
          telegram: (() => {
            const t = raw.telegram;
            if (typeof t !== "object" || t === null) {
              return { enabled: false, botUsername: "", token: "", apiBase: "" };
            }
            const o = t;
            return {
              enabled: o.enabled === true,
              botUsername: typeof o.botUsername === "string" ? o.botUsername.trim() : "",
              token: typeof o.token === "string" ? o.token : "",
              apiBase: typeof o.apiBase === "string" ? o.apiBase.trim() : "",
              // PASSTHROUGH, never defaulted: a missing `proxy` stays undefined so
              // the persisted block omits the key entirely and the backend keeps
              // the stored one (defaulting '' here would mean "explicit direct"
              // and silently strip the bot proxy on the first save).
              proxy: typeof o.proxy === "string" ? o.proxy : void 0,
              deletedBots: Array.isArray(o.deletedBots) ? o.deletedBots.filter((x) => typeof x === "string") : []
            };
          })(),
          // Same tolerance for the Social block: a partial object from an older
          // settings.json must never break the load.
          social: (() => {
            const s0 = raw.social;
            if (typeof s0 !== "object" || s0 === null) return { enabled: true, bots: [] };
            const o = s0;
            return {
              // Absent field = on: an older settings.json must not silently pause
              // every support bot after the update.
              enabled: o.enabled !== false,
              // PASSTHROUGH, never defaulted: a missing key stays undefined so the
              // persisted block omits it and the backend keeps the stored budget
              // (defaulting here would reset the owner's number on every save).
              compactAtTokens: typeof o.compactAtTokens === "number" ? o.compactAtTokens : void 0,
              bots: Array.isArray(o.bots) ? o.bots.map((b) => ({
                id: typeof b.id === "string" ? b.id : "",
                name: typeof b.name === "string" ? b.name : "",
                platform: b.platform === "bale" ? "bale" : "telegram",
                token: typeof b.token === "string" ? b.token : "",
                enabled: b.enabled === true,
                desk: typeof b.desk === "string" ? b.desk : void 0,
                username: typeof b.username === "string" ? b.username : void 0,
                systemPrompt: typeof b.systemPrompt === "string" ? b.systemPrompt : ""
              })) : []
            };
          })(),
          subagentModels: (() => {
            if (typeof raw.subagentModels !== "object" || raw.subagentModels === null) return {};
            return withOtherSlotsFilled(raw.subagentModels);
          })(),
          subagentThinking: (() => {
            if (raw.subagentThinking === void 0 || raw.subagentThinking === null) {
              return { explore: "low" };
            }
            if (typeof raw.subagentThinking !== "object") return {};
            const m = { ...raw.subagentThinking };
            for (const k of Object.keys(m)) m[k] === "max" && (m[k] = "xhigh");
            return m;
          })(),
          // Coerce numbers defensively: settings.json may round-trip numbers
          // through JSON safely, but the IPC layer or an older settings file
          // can hand us string-shaped digits ("30") or null. Accept anything that
          // coerces to a valid value rather than silently falling back to the
          // default — the user did set it, so don't erase their choice.
          cacheTtlMinutes: coercePositiveInt(raw.cacheTtlMinutes, 60),
          historyLimit: coerceNonNegInt(raw.historyLimit, 0),
          // The agent clamps this to [1500, 12000] when it builds the catalog, so a
          // hand-edited file cannot disable the skill list entirely.
          skillCatalogMaxChars: coerceBoundedInt(raw.skillCatalogMaxChars, 6e3, 1500, 12e3),
          // 0 is a valid, deliberate value (page fetch disabled) — keep it.
          webSearchAutoFetch: coerceBoundedInt(raw.webSearchAutoFetch, 5, 0, 10),
          // Hard desktop-control switch: absent/false in old settings files = OFF.
          computerUse: raw.computerUse === true,
          // Hard browsing switch: absent/false in old settings files = OFF, which is
          // also what stops the agent from opening a browser window on its own.
          browserUse: raw.browserUse === true,
          // Rows for removed engines (e.g. Google Custom Search, sunset by Google)
          // are dropped here so they disappear from Settings → Plugins on reload.
          searchPlugins: searchPlugins.length > 0 ? searchPlugins : [{ kind: "duckduckgo", label: "DuckDuckGo", enabled: true, order: 0 }],
          // Hand-edited or half-written rows are dropped rather than kept as a
          // broken source the browse UI would keep retrying: a marketplace with no
          // repo cannot be read at all.
          marketplaces: (() => {
            const rows = (Array.isArray(raw.marketplaces) ? raw.marketplaces : []).filter((m) => !!m && typeof m.repo === "string" && !!m.repo.trim()).map((m) => ({
              repo: m.repo.trim(),
              // The kind survives the round-trip: dropping it here silently
              // filed EVERY marketplace under the Plugins tab after a reload.
              ...m.kind ? { kind: m.kind } : {},
              ...m.label ? { label: m.label } : {},
              ...m.path ? { path: m.path } : {},
              ...m.git_ref ? { git_ref: m.git_ref } : {}
            }));
            const fileVersion = Number(
              raw.marketplaceDefaultsVersion ?? 0
            );
            if (!("marketplaces" in raw)) return DEFAULT_MARKETPLACES;
            return mergeShippedMarketplaces(
              rows,
              DEFAULT_MARKETPLACES,
              fileVersion,
              MARKETPLACE_DEFAULTS_VERSION
            );
          })(),
          // The file now CARRIES the current default set (the merge above applied
          // it), so it is stamped as such: re-running the merge on every launch
          // would keep re-adding the kinds it missed and never let the file settle.
          marketplaceDefaultsVersion: MARKETPLACE_DEFAULTS_VERSION,
          searchConsole: migratedSc,
          recentModels: Array.isArray(raw.recentModels) ? normalizeRecentModels(raw.recentModels) : [],
          checkedModels: normalizeCheckedModels(raw.checkedModels),
          sidebarOpen: raw.sidebarOpen !== false,
          rightPanelOpen: raw.rightPanelOpen === true,
          workspaceColors: raw.workspaceColors ?? {},
          workspaceRunModes: normalizeWorkspaceRunModes(raw.workspaceRunModes),
          pinnedWorkspaces: Array.isArray(raw.pinnedWorkspaces) ? raw.pinnedWorkspaces : [],
          pinnedChats: Array.isArray(raw.pinnedChats) ? raw.pinnedChats : [],
          scheduleRunsSeen: normalizeScheduleRunsSeen(raw.scheduleRunsSeen),
          ownerQuestionsSeen: normalizeOwnerQuestionsSeen(
            raw.ownerQuestionsSeen
          ),
          workspaces,
          activeWorkspaceKey,
          workspaceViews,
          workspaceLastUsedAt: initialWorkspaceBuckets?.lastUsedAt ?? {},
          chats: loadedChats,
          activeChatId: restoredView.activeChatId,
          openChatIds: restoredView.openChatIds,
          visibleChatIds: restoredView.visibleChatIds,
          chatWindowSizes: restoredView.chatWindowSizes,
          chatLayout: restoredView.chatLayout,
          chatTree: restoredView.chatTree,
          savedChatTree: restoredView.savedChatTree,
          windowFullscreenId: restoredView.windowFullscreenId,
          recentlyClosedChatTabs: restoredView.recentlyClosedChatTabs,
          // Self-clean pre-existing empty chats left on disk by older builds (a
          // fresh tab used to persist immediately). They stay usable in-memory
          // but are queued for file deletion on the next persist; live chats that
          // already have messages are untouched. In-memory-only empty tabs can
          // never appear here (they are filtered from disk writes), so this only
          // ever matches stale files.
          deletedChatIds: [
            .../* @__PURE__ */ new Set([
              ...get().deletedChatIds,
              // Self-clean stale empty chats left on disk by older builds (a fresh
              // tab used to persist immediately). Only chats whose BODY is really
              // in memory and empty qualify — an index-only row must never be
              // queued for deletion, or the migration's own rows would wipe the
              // sidebar on the first load.
              ...loadedChats.filter((c) => c.hydrated === true && (c.messages?.length ?? 0) === 0).map((c) => c.id)
            ])
          ]
        });
        {
          const wanted = new Set(
            [activeId, ...openChatIds, ...visibleChatIds].filter(Boolean)
          );
          for (const id of wanted) void ensureChatTail(id);
        }
      },
      persist: () => {
        persistWorkspaceBuckets(get());
        if (get().anyStreaming()) {
          const now = Date.now();
          if (now - lastMidStreamPersist >= MID_STREAM_MS) {
            lastMidStreamPersist = now;
            writeChatsNow(get());
          } else {
            persistSoon();
          }
          return;
        }
        lastMidStreamPersist = 0;
        writeStateNow(get());
      },
      flushNow: () => {
        return flushPendingPersist();
      },
      setProviderConfig: (patch) => {
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map(
              (p) => p.id === s.settings.activeProviderId ? { ...p, ...patch } : p
            ),
            activeProviderId: s.settings.activeProviderId
          }
        }));
        get().persist();
      },
      updateProvider: (id, patch) => {
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map(
              (p) => p.id === id ? normalizeProvider({ ...p, ...patch }) : p
            ),
            activeProviderId: s.settings.activeProviderId
          }
        }));
        get().persist();
      },
      addProvider: () => {
        const id = `custom-${Date.now().toString(36)}`;
        const provider = {
          id,
          // Nameless on purpose: the Settings form's Name input must open EMPTY.
          // UI labels fall back via providerDisplayName() until the user names it;
          // a Save (or the next load's normalizeProvider) backfills the kind name.
          name: "",
          kind: "custom",
          apiKeys: [],
          baseUrl: "",
          model: "",
          models: []
        };
        set((s) => ({
          settings: { ...s.settings, providers: [...s.settings.providers, provider] }
        }));
        get().persist();
        return id;
      },
      removeProvider: (id) => {
        set((s) => {
          const providers = s.settings.providers.filter((p) => p.id !== id);
          const out = providers.length > 0 ? providers : defaultProviders();
          const active = s.settings.activeProviderId === id || !out.some((p) => p.id === s.settings.activeProviderId) ? out[0].id : s.settings.activeProviderId;
          return {
            settings: { ...s.settings, providers: out, activeProviderId: active },
            // Tombstone the id: the store unions providers by id, so without this
            // the removed row would be restored by the next settings write.
            deletedProviderIds: s.deletedProviderIds.includes(id) ? s.deletedProviderIds : [...s.deletedProviderIds, id]
          };
        });
        get().persist();
      },
      setActiveProvider: (id) => {
        set((s) => {
          if (!s.settings.providers.some((p) => p.id === id)) return {};
          return { settings: { ...s.settings, activeProviderId: id } };
        });
        get().persist();
      },
      setProviderModels: (id, models) => {
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map(
              (p) => p.id === id ? {
                ...p,
                models: Array.from(new Set(models.filter(Boolean))),
                // Explicitly re-added models are no longer hidden.
                removedModels: (p.removedModels ?? []).filter((m) => !models.includes(m)),
                // Manual models survive as long as they are still in the list.
                addedModels: (p.addedModels ?? []).filter((m) => models.includes(m))
              } : p
            )
          }
        }));
        get().persist();
      },
      // افزودن دستی یک مدل به پروایدر: هم به لیست ظاهری اضافه می‌شود و هم در
      // addedModels ثبت می‌شود تا فچ‌های بعدی (حتی ناموفق) آن را حذف نکنند.
      // افزودن دستی مدل + ثبت اختیاری کانتکست دستی؛ ورودی دستی کانتکست فقط برای
      // kind‌هایی معنا دارد که /models‌شان پنجره‌ی قابل‌اعتماد گزارش نمی‌کند
      // (`manualContextInput` در PROVIDER_META — همین یک رجیستری، بدون چک done‌شده‌ی kind).
      addManualModel: (id, model, contextTokens) => {
        const m = model.trim();
        if (!m) return;
        const ctx = typeof contextTokens === "number" && Number.isFinite(contextTokens) && contextTokens > 0 ? Math.floor(contextTokens) : void 0;
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => {
              if (p.id !== id) return p;
              const bare = m.startsWith(`${p.id}/`) ? m.slice(p.id.length + 1) : m;
              const acceptsManual = !!PROVIDER_META[p.kind]?.manualContextInput;
              const manual = ctx !== void 0 && acceptsManual ? { ...p.manualContextMap ?? {}, [bare]: ctx } : p.manualContextMap;
              return {
                ...p,
                models: Array.from(/* @__PURE__ */ new Set([...p.models ?? [], m])),
                addedModels: Array.from(/* @__PURE__ */ new Set([...p.addedModels ?? [], m])),
                removedModels: (p.removedModels ?? []).filter((x) => x !== m),
                ...manual !== void 0 ? { manualContextMap: manual } : {}
              };
            })
          }
        }));
        get().persist();
      },
      // ویرایش/حذف مقدار دستی کانتکست یک مدل دستی (کلید نرمال‌شده‌ی bare). مثل
      // افزودن، فقط برای kind‌های دارای manualContextInput اعمال می‌شود.
      setManualModelContext: (id, model, contextTokens) => {
        const m = model.trim();
        if (!m) return;
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => {
              if (p.id !== id) return p;
              if (!PROVIDER_META[p.kind]?.manualContextInput) return p;
              const bare = m.startsWith(`${p.id}/`) ? m.slice(p.id.length + 1) : m;
              const next = { ...p.manualContextMap ?? {} };
              if (contextTokens === null || !(contextTokens > 0)) delete next[bare];
              else next[bare] = Math.floor(contextTokens);
              return { ...p, manualContextMap: next };
            })
          }
        }));
        get().persist();
      },
      // ثبت/حذف پرچم دستی reasoning برای یک مدل دستی (کلید نرمال‌شده‌ی bare).
      // برخلاف کانتکست، به kind گیت‌وی وابسته نیست: هر مدلی که کاربر دستی اضافه
      // کرده می‌تواند reasoning-capable اعلام شود تا pill تغییر effort در کامپوزر
      // نمایش داده شود و reasoning_effort به بک‌اند ارسال گردد.
      setManualModelReasoning: (id, model, reasoning) => {
        const m = model.trim();
        if (!m) return;
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => {
              if (p.id !== id) return p;
              const bare = m.startsWith(`${p.id}/`) ? m.slice(p.id.length + 1) : m;
              const next = { ...p.manualReasoningMap ?? {} };
              if (reasoning === null) {
                delete next[bare];
                delete next[m];
              } else {
                next[bare] = reasoning;
              }
              return { ...p, manualReasoningMap: next };
            })
          }
        }));
        get().persist();
      },
      // حذف یک مدل دستی به‌همراه مقادیر دستی کانتکست و reasoning آن.
      removeManualModel: (id, model) => {
        const m = model.trim();
        if (!m) return;
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => {
              if (p.id !== id) return p;
              const bare = m.startsWith(`${p.id}/`) ? m.slice(p.id.length + 1) : m;
              const next = { ...p.manualContextMap ?? {} };
              delete next[bare];
              delete next[m];
              const nextReasoning = { ...p.manualReasoningMap ?? {} };
              delete nextReasoning[bare];
              delete nextReasoning[m];
              return {
                ...p,
                models: (p.models ?? []).filter((x) => x !== m),
                addedModels: (p.addedModels ?? []).filter((x) => x !== m),
                manualContextMap: next,
                manualReasoningMap: nextReasoning
              };
            })
          }
        }));
        get().persist();
      },
      setProviderContextMap: (id, contextMap) => {
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => p.id === id ? { ...p, contextMap } : p)
          }
        }));
        get().persist();
      },
      setProviderPricingMap: (id, pricingMap) => {
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => p.id === id ? { ...p, pricingMap } : p)
          }
        }));
        get().persist();
      },
      setProviderReasoningMap: (id, reasoningMap) => {
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => p.id === id ? { ...p, reasoningMap } : p)
          }
        }));
        get().persist();
      },
      setProviderVisionMap: (id, visionMap) => {
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => p.id === id ? { ...p, visionMap } : p)
          }
        }));
        get().persist();
      },
      /** Record that a provider+model DEMONSTRABLY reasoned (its response streamed
       *  reasoning content). Positive evidence only: a call that produced no
       *  reasoning proves nothing, so `false` is never written and a model that
       *  reasoned once stays marked. Stored under the RAW wire id — a gateway's id
       *  can itself be vendor-namespaced ("nvidia/nemotron-…"), so it must not be
       *  normalized against the provider id. A no-op once recorded, because this
       *  runs on every usage event of every step. */
      learnModelReasoning: (id, model) => {
        const m = model.trim();
        if (!m) return;
        const p = get().settings.providers.find((x) => x.id === id);
        if (!p || (p.observedReasoningMap ?? {})[m] === true) return;
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map(
              (row) => row.id === id ? {
                ...row,
                observedReasoningMap: { ...row.observedReasoningMap ?? {}, [m]: true }
              } : row
            )
          }
        }));
        get().persist();
      },
      setProviderThinkingLevelsMap: (id, thinkingLevelsMap) => {
        set((s) => ({
          settings: {
            ...s.settings,
            providers: s.settings.providers.map((p) => p.id === id ? { ...p, thinkingLevelsMap } : p)
          }
        }));
        get().persist();
      },
      // ترمیم خودکار ارجاع‌های مدلِ ازکاتالوگ‌رفته: وقتی لیست زنده‌ی /models
      // می‌آید، مدل‌های حذف‌شده/تغییرنام‌یافته‌ی پروایدر دیگر معتبر نیستند.
      // چت‌هایی که هنوز روی چنین مدلی هستند به اولین مدل معتبر برمی‌گردند و
      // recents همان پروایدر پاکسازی می‌شوند تا ارسال بعدی هرگز با خطای
      // «No such model» شکست نخورد. updatedAt عمداً دست نمی‌خورد تا ترتیب
      // چت‌ها در سایدبار جابه‌جا نشود.
      healStaleModels: (providerId, validModels) => {
        if (validModels.length === 0) return;
        const bare = (m) => m.startsWith(`${providerId}/`) ? m.slice(providerId.length + 1) : m;
        const valid = new Set(validModels.map(bare));
        const fallback = bare(validModels[0]);
        set((s) => ({
          chats: s.chats.map((c) => {
            const owner = c.providerId ?? s.settings.activeProviderId;
            if (owner !== providerId || !c.model || valid.has(bare(c.model))) return c;
            return { ...c, model: fallback };
          }),
          recentModels: s.recentModels.filter(
            (r) => r.providerId !== providerId || valid.has(bare(r.model))
          ),
          checkedModels: s.checkedModels.filter(
            (c) => c.providerId !== providerId || valid.has(bare(c.model))
          )
        }));
        get().persist();
      },
      setMcpServers: (mcpServers) => {
        set((s) => ({ settings: { ...s.settings, mcpServers } }));
        get().persist();
      },
      addMcpServer: (name, cfg) => {
        set((s) => {
          const mcpServers = { ...s.settings.mcpServers ?? {}, [name]: cfg };
          return { settings: { ...s.settings, mcpServers } };
        });
        get().persist();
        void saveMcp(name, cfg);
      },
      updateMcpServer: (name, cfg) => {
        set((s) => {
          const mcpServers = { ...s.settings.mcpServers ?? {}, [name]: cfg };
          return { settings: { ...s.settings, mcpServers } };
        });
        get().persist();
        void saveMcp(name, cfg);
      },
      removeMcpServer: (name) => {
        if (get().builtinMcp.includes(name)) return;
        set((s) => {
          const mcpServers = { ...s.settings.mcpServers ?? {} };
          delete mcpServers[name];
          const mcpEnabled = (s.settings.mcpEnabled ?? []).filter((n) => n !== name);
          return { settings: { ...s.settings, mcpServers, mcpEnabled } };
        });
        get().persist();
        void deleteMcp(name);
      },
      setMcpEnabled: (name, on) => {
        set((s) => {
          const cur = new Set(s.settings.mcpEnabled ?? []);
          if (on) cur.add(name);
          else cur.delete(name);
          return { settings: { ...s.settings, mcpEnabled: [...cur] } };
        });
        get().persist();
      },
      setSystemPrompt: (mode, text) => {
        set((s) => ({
          settings: {
            ...s.settings,
            systemPrompts: { ...s.settings.systemPrompts ?? {}, [mode]: text }
          }
        }));
        get().persist();
      },
      setRunMode: (key, runMode) => {
        set((s) => ({ workspaceRunModes: { ...s.workspaceRunModes, [key]: runMode } }));
        get().persist();
      },
      activeRunMode: () => {
        const s = get();
        return normalizeRunMode(s.workspaceRunModes[s.activeWorkspaceKey]);
      },
      removeMode: (id) => {
        set((s) => {
          const modes = (s.settings.modes ?? []).filter((m) => m.id !== id);
          const systemPrompts = { ...s.settings.systemPrompts ?? {} };
          delete systemPrompts[id];
          return { settings: { ...s.settings, modes, systemPrompts } };
        });
        get().persist();
      },
      setRoot: (root) => {
        set({ root, outsideAllowed: false, outsideFolders: [] });
        get().persist();
      },
      setTheme: (theme) => {
        set({ theme });
        document.documentElement.dataset.theme = theme;
        try {
          localStorage.setItem("coder:theme", theme);
        } catch {
        }
      },
      setFontSize: (fontSize) => {
        const n = Math.min(24, Math.max(10, Math.round(fontSize)));
        document.documentElement.style.setProperty("--chat-font-size", `${n}px`);
        set({ fontSize: n });
        get().persist();
      },
      setViewerFontSize: (viewerFontSize) => {
        const n = Math.min(24, Math.max(9, Math.round(viewerFontSize)));
        document.documentElement.style.setProperty("--viewer-font-size", `${n}px`);
        set({ viewerFontSize: n });
        get().persist();
      },
      setTerminalFontSize: (terminalFontSize) => {
        const n = Math.min(24, Math.max(9, Math.round(terminalFontSize)));
        document.documentElement.style.setProperty("--terminal-font-size", `${n}px`);
        applyTerminalFontSize(n);
        set({ terminalFontSize: n });
        get().persist();
      },
      setDataPath: (dataPath) => {
        set({ dataPath: (dataPath ?? "").trim() });
        get().persist();
      },
      setBackupPath: (backupPath) => {
        set({ backupPath: (backupPath ?? "").trim() });
        get().persist();
      },
      setUpdateFeedUrl: (url) => {
        set({ updateFeedUrl: (url ?? "").trim() });
        get().persist();
      },
      setSttProviderId: (id) => {
        set({ sttProviderId: (id ?? "").trim() });
        get().persist();
      },
      setSttModel: (m) => {
        set({ sttModel: (m ?? "").trim() || "whisper-1" });
        get().persist();
      },
      setSttFallbacks: (f) => {
        set({ sttFallbacks: normalizeSttFallbacks(f) });
        get().persist();
      },
      setCustomSubagents: (rows) => {
        set({ customSubagents: withBuiltinSubagents(normalizeCustomSubagents(rows)) });
        get().persist();
      },
      setToolFallbacks: (slot, rows) => {
        set((s) => {
          const toolFallbacks = { ...s.toolFallbacks };
          const clean = normalizeToolFallbackRows(rows);
          if (clean.length) toolFallbacks[slot] = clean;
          else delete toolFallbacks[slot];
          return { toolFallbacks };
        });
        get().persist();
      },
      setSttLanguage: (l) => {
        set({ sttLanguage: (l ?? "").trim().toLowerCase() });
        get().persist();
      },
      setLiveProviderId: (id) => {
        set({ liveProviderId: (id ?? "").trim() });
        get().persist();
      },
      setSocial: (patch) => {
        set((s) => ({ social: { ...s.social, ...patch } }));
        get().persist();
      },
      setChatSocialMode: (id, mode) => {
        const prev = useStore2.getState().chats.find((c) => c.id === id)?.social?.mode;
        const stamp = Date.now();
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id ? { ...c, social: { ...c.social ?? {}, mode }, updatedAt: stamp } : c
          )
        }));
        void api.socialSetThreadMode?.(id, mode).then((ok) => {
          if (ok === false) {
            set((s) => ({
              chats: s.chats.map(
                (c) => c.id === id ? { ...c, social: { ...c.social ?? {}, mode: prev } } : c
              )
            }));
          }
        });
      },
      markChatUnreadFromBridge: (id) => {
        if (useStore2.getState().activeChatId === id) return;
        set(
          (s) => s.unreadChats.includes(id) ? s : { unreadChats: [...s.unreadChats, id] }
        );
      },
      clearChatOwnerQuestion: (id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id && c.social ? { ...c, social: { ...c.social, ownerQuestion: void 0 } } : c
          )
        }));
        void get().persist();
      },
      setTelegram: (patch) => {
        set((s) => ({ telegram: { ...s.telegram, ...patch } }));
        get().persist();
      },
      setLiveModel: (m) => {
        set({ liveModel: (m ?? "").trim() });
        get().persist();
      },
      setLiveVoice: (v) => {
        set({ liveVoice: (v ?? "").trim() });
        get().persist();
      },
      setLiveVoiceSession: (liveVoiceChatId, state) => {
        set({ liveVoiceChatId, liveVoiceState: state });
      },
      setTtsProviderId: (id) => {
        set({ ttsProviderId: (id ?? "").trim() });
        get().persist();
      },
      setTtsModel: (m) => {
        set({ ttsModel: (m ?? "").trim() });
        get().persist();
      },
      setTtsVoice: (v) => {
        set({ ttsVoice: (v ?? "").trim() });
        get().persist();
      },
      setTtsFallbacks: (f) => {
        set({ ttsFallbacks: normalizeTtsFallbacks(f) });
        get().persist();
      },
      setImageProviderId: (id) => {
        set({ imageProviderId: (id ?? "").trim() });
        get().persist();
      },
      setImageModel: (m) => {
        set({ imageModel: (m ?? "").trim() });
        get().persist();
      },
      setImageFallbacks: (f) => {
        set({ imageFallbacks: normalizeMediaFallbacks(f) });
        get().persist();
      },
      setVideoProviderId: (id) => {
        set({ videoProviderId: (id ?? "").trim() });
        get().persist();
      },
      setVideoModel: (m) => {
        set({ videoModel: (m ?? "").trim() });
        get().persist();
      },
      setVideoFallbacks: (f) => {
        set({ videoFallbacks: normalizeMediaFallbacks(f) });
        get().persist();
      },
      setWebSearchAutoFetch: (n) => {
        const r = Math.round(n);
        set({ webSearchAutoFetch: Number.isFinite(r) ? Math.max(0, Math.min(10, r)) : 5 });
        get().persist();
      },
      setSubagentModel: (agent, model) => {
        set((s) => {
          const subagentModels = { ...s.subagentModels };
          if (model) subagentModels[agent] = model;
          else delete subagentModels[agent];
          return { subagentModels };
        });
        get().persist();
        void pushSlotModel(agent, model);
      },
      setSubagentThinking: (agent, level) => {
        set((s) => {
          const subagentThinking = { ...s.subagentThinking };
          if (level) subagentThinking[agent] = level;
          else delete subagentThinking[agent];
          return { subagentThinking };
        });
        get().persist();
      },
      setMemoryTtlConfig: (c) => {
        set({
          cacheTtlMinutes: typeof c.cache === "number" && c.cache > 0 ? Math.round(c.cache) : get().cacheTtlMinutes
        });
        get().persist();
      },
      setHistoryLimit: (n) => {
        set({ historyLimit: Math.max(0, Math.round(n) || 0) });
        get().persist();
      },
      setSkillCatalogMaxChars: (n) => {
        set({ skillCatalogMaxChars: Math.min(12e3, Math.max(1500, Math.round(n) || 6e3)) });
        get().persist();
      },
      setSearchPlugins: (plugins) => {
        set({ searchPlugins: plugins });
        get().persist();
      },
      setMarketplaces: (marketplaces) => {
        set({ marketplaces });
        get().persist();
      },
      setSearchConsole: (patch) => {
        set((s) => ({ searchConsole: { ...s.searchConsole, ...patch } }));
        get().persist();
      },
      setLocalModels: (patch) => {
        set((s) => ({ localModels: { ...s.localModels, ...patch } }));
        get().persist();
      },
      setSidebarOpen: (sidebarOpen) => {
        set({ sidebarOpen });
        persistPanelsSoon();
      },
      toggleSidebar: () => {
        const next = !get().sidebarOpen;
        get().setSidebarOpen(next);
      },
      setRightPanelOpen: (rightPanelOpen) => {
        set({ rightPanelOpen });
        persistPanelsSoon();
      },
      toggleRightPanel: () => {
        const next = !get().rightPanelOpen;
        get().setRightPanelOpen(next);
      },
      setTerminalPanelOpen: (terminalPanelOpen) => {
        set((s) => ({
          terminalPanelOpen,
          terminalFullscreen: terminalPanelOpen ? s.terminalFullscreen : false
        }));
        persistTerminalPanel(terminalPanelOpen);
        if (!terminalPanelOpen) persistTerminalFullscreen(false);
      },
      toggleTerminalPanel: () => {
        const next = !get().terminalPanelOpen;
        get().setTerminalPanelOpen(next);
      },
      setTerminalFullscreen: (v) => {
        if (v && !get().terminalPanelOpen) get().setTerminalPanelOpen(true);
        persistTerminalFullscreen(v);
        set({ terminalFullscreen: v });
      },
      toggleTerminalFullscreen: () => {
        get().setTerminalFullscreen(!get().terminalFullscreen);
      },
      setTerminalHeight: (px) => {
        const next = clampTerminalHeight(px);
        persistTerminalHeight(next);
        set({ terminalHeight: next });
      },
      setRecentModels: (recentModels) => {
        set({ recentModels });
        get().persist();
      },
      setCheckedModels: (checkedModels) => {
        set({ checkedModels: capCheckedModels(checkedModels) });
        get().persist();
      },
      addRecentModel: (model, providerId) => {
        const m = (model || "").trim();
        if (!m) return;
        const pid = providerId || "";
        const now = Date.now();
        set((s) => {
          const prev = s.recentModels.find((x) => x.model === m && x.providerId === pid);
          const pinned = prev?.pinned === true;
          const rest = s.recentModels.filter((x) => x.model !== m || x.providerId !== pid);
          const entry = { providerId: pid, model: m, lastUsed: now, ...pinned ? { pinned: true } : {} };
          const pinnedRest = sortRecentModels(rest.filter((x) => x.pinned)).slice(0, MAX_PINNED_RECENT_MODELS);
          const unpinnedRest = sortRecentModels(rest.filter((x) => !x.pinned));
          const recentModels = pinned ? [entry, ...pinnedRest, ...unpinnedRest].slice(0, 20) : [...pinnedRest, entry, ...unpinnedRest].slice(0, 20);
          return { recentModels };
        });
        get().persist();
      },
      removeRecentModel: (model, providerId) => {
        const m = (model || "").trim();
        if (!m) return;
        const pid = providerId || "";
        set((s) => ({
          recentModels: s.recentModels.filter((x) => x.model !== m || x.providerId !== pid || x.pinned)
        }));
        get().persist();
      },
      togglePinRecentModel: (model, providerId) => {
        const m = (model || "").trim();
        if (!m) return false;
        const pid = providerId || "";
        let pinnedNow = false;
        let changed = false;
        set((s) => {
          const target = s.recentModels.find((x) => x.model === m && x.providerId === pid);
          if (!target) return {};
          if (target.pinned) {
            changed = true;
            return { recentModels: sortRecentModels(s.recentModels.map((x) => x.model === m && x.providerId === pid ? { ...x, pinned: void 0 } : x)) };
          }
          if (s.recentModels.filter((x) => x.pinned).length >= MAX_PINNED_RECENT_MODELS) return {};
          pinnedNow = true;
          changed = true;
          return { recentModels: sortRecentModels(s.recentModels.map((x) => x.model === m && x.providerId === pid ? { ...x, pinned: true } : x)) };
        });
        if (changed) get().persist();
        return pinnedNow;
      },
      newChat: (mode) => {
        if (get().workspaces.length === 0 && get().chats.length === 0 && get().defaultWorkspaceDir) {
          get().switchWorkspace(get().createWorkspace(get().defaultWorkspaceDir));
        }
        const chat = makeChat(mode ?? "ask");
        const s = useStore2.getState();
        const key = s.activeWorkspaceKey;
        const root = workspaceRootForKey(s, key);
        chat.root = root || void 0;
        const activeChatId = chat.id;
        set((st) => {
          const openChatIds = st.openChatIds.includes(activeChatId) ? st.openChatIds : [...st.openChatIds, activeChatId];
          persistOpenState(openChatIds, activeChatId);
          const single = st.visibleChatIds.length <= 1 && leafCount(st.chatTree) <= 1;
          const workspaceLastUsedAt = { ...st.workspaceLastUsedAt, [key]: Date.now() };
          if (single) {
            persistVisibleChats([activeChatId]);
            persistChatTree(null);
            return { chats: [...st.chats, chat], activeChatId, openChatIds, visibleChatIds: [activeChatId], chatTree: null, rightPanelOpen: false, workspaceLastUsedAt };
          }
          const base = ensureTree(st.chatTree, st.visibleChatIds, st.chatLayout);
          const chatTree = openBeside(base, activeChatId, st.activeChatId, smartAppendDir(st.chatLayout));
          const mirrors = persistTreeMirrors(chatTree, st.chatLayout);
          return { chats: [...st.chats, chat], activeChatId, openChatIds, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes, chatLayout: mirrors.chatLayout, chatTree, rightPanelOpen: false, workspaceLastUsedAt };
        });
        get().persist();
        focusChatInputSoon(activeChatId);
        return activeChatId;
      },
      newChatInRoot: (root, mode) => {
        const key = workspaceKey(root ?? "");
        if (!get().workspaces.some((w) => w.key === key)) get().createWorkspace(root ?? "");
        if (get().activeWorkspaceKey !== key) get().switchWorkspace(key);
        return get().newChat(mode);
      },
      createWorkspace: (root) => {
        const key = workspaceKey(root ?? "");
        const ws = makeWorkspace(root ?? "");
        set((s) => {
          const workspaces = s.workspaces.some((w) => w.key === key) ? s.workspaces : [...s.workspaces, ws];
          return { workspaces };
        });
        get().persist();
        return key;
      },
      switchWorkspace: (key) => {
        const s = get();
        const now = Date.now();
        const lastUsedAt = { ...s.workspaceLastUsedAt, [key]: now };
        if (key === s.activeWorkspaceKey) {
          set({ workspaceLastUsedAt: lastUsedAt });
          persistWorkspaceBuckets(useStore2.getState());
          return;
        }
        const views = { ...s.workspaceViews };
        views[s.activeWorkspaceKey] = sanitizeWorkspaceView(
          liveWorkspaceView(s),
          s.chats,
          s.activeWorkspaceKey,
          s.chatLayout
        );
        const restored = sanitizeWorkspaceView(
          views[key],
          s.chats,
          key,
          s.chatLayout
        );
        views[key] = restored;
        const nextRoot = workspaceRootForKey(s, key);
        set({
          activeWorkspaceKey: key,
          workspaceViews: views,
          workspaceLastUsedAt: lastUsedAt,
          ...viewFields(restored),
          // Moving into another project re-arms the outside-workspace permission
          // prompts, exactly like setRoot does.
          root: nextRoot,
          outsideAllowed: false,
          outsideFolders: []
        });
        persistViewToLegacy(restored);
        persistWorkspaceBuckets(useStore2.getState());
      },
      requestWorkspaceListFocus: () => {
        set((s) => ({ workspaceListFocusSeq: s.workspaceListFocusSeq + 1 }));
      },
      requestSidebarFocus: () => {
        set((s) => ({ sidebarFocusSeq: s.sidebarFocusSeq + 1 }));
      },
      setWorkspaceOrder: (keys) => {
        set((s) => {
          const ordered = [...keys].map((k) => s.workspaces.find((w) => w.key === k)).filter((w) => Boolean(w));
          const known = new Set(ordered.map((w) => w.key));
          for (const w of s.workspaces) if (!known.has(w.key)) ordered.push(w);
          return { workspaces: ordered };
        });
        get().persist();
      },
      deleteChat: (id) => {
        abortChatStream(get().chatAborts[id]);
        historyStacks.delete(id);
        set((s) => {
          const chats = s.chats.filter((c) => c.id !== id);
          const openChatIds = s.openChatIds.filter((cid) => cid !== id);
          let activeChatId = s.activeChatId;
          if (s.activeChatId === id) {
            const idx = s.openChatIds.indexOf(id);
            const remaining = openChatIds;
            activeChatId = remaining[Math.min(Math.max(idx - 1, 0), remaining.length - 1)] ?? chats[chats.length - 1]?.id ?? "";
            if (!remaining.includes(activeChatId) && activeChatId) remaining.push(activeChatId);
          }
          const finalOpen = openChatIds.includes(activeChatId) || !activeChatId ? openChatIds : [...openChatIds, activeChatId];
          persistOpenState(finalOpen, activeChatId);
          const validIds = new Set(chats.map((c) => c.id));
          const baseTree = s.chatTree ?? buildFromList(s.visibleChatIds, treeDirFromLayout(s.chatLayout));
          const normalized = normalizeTree(removeChat(baseTree, id), validIds);
          const fallbackVisible = normalizeVisibleChats(s.visibleChatIds.filter((cid) => cid !== id), validIds, activeChatId);
          const chatTree = normalized ?? (fallbackVisible.length > 0 ? buildFromList(fallbackVisible, treeDirFromLayout(s.chatLayout)) : null);
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
          const visibleChatIds = mirrors.visibleChatIds.length > 0 ? mirrors.visibleChatIds : fallbackVisible;
          const chatWindowSizes = mirrors.chatWindowSizes;
          const chatAborts = { ...s.chatAborts };
          delete chatAborts[id];
          const chatBusy = { ...s.chatBusy };
          delete chatBusy[id];
          const workspaceViews = { ...s.workspaceViews };
          for (const [key, view] of Object.entries(workspaceViews)) {
            if (key === s.activeWorkspaceKey) continue;
            const held = view.activeChatId === id || view.openChatIds.includes(id) || view.visibleChatIds.includes(id) || view.recentlyClosedChatTabs.some((r) => r.id === id) || (view.chatTree ? containsChat(view.chatTree, id) : false);
            if (held) workspaceViews[key] = sanitizeWorkspaceView(view, chats, key, s.chatLayout);
          }
          return {
            chats,
            activeChatId,
            openChatIds: finalOpen,
            visibleChatIds,
            chatWindowSizes,
            chatTree,
            chatAborts,
            chatBusy,
            workspaceViews,
            deletedChatIds: [...s.deletedChatIds, id],
            pinnedChats: s.pinnedChats.filter((k) => k !== id),
            unreadChats: s.unreadChats.filter((cid) => cid !== id)
          };
        });
        get().persist();
        runChatDeleteHooks([id]);
      },
      deleteWorkspace: (key) => {
        const doomed = get().chats.filter((c) => chatWorkspaceKey(c) === key).map((c) => c.id);
        for (const id of doomed) {
          abortChatStream(get().chatAborts[id]);
          historyStacks.delete(id);
        }
        set((s) => {
          const chats = s.chats.filter((c) => chatWorkspaceKey(c) !== key);
          const workspaces = s.workspaces.filter((w) => w.key !== key);
          const doomedIds = new Set(
            s.chats.filter((c) => chatWorkspaceKey(c) === key).map((c) => c.id)
          );
          const pinnedWorkspaces = s.pinnedWorkspaces.filter((k) => k !== key);
          const pinnedChats = s.pinnedChats.filter((k) => !doomedIds.has(k));
          const chatAborts = { ...s.chatAborts };
          for (const id of doomed) delete chatAborts[id];
          const workspaceLastUsedAt = { ...s.workspaceLastUsedAt };
          delete workspaceLastUsedAt[key];
          const workspaceViews = {};
          for (const [k, view] of Object.entries(s.workspaceViews)) {
            if (k === key) continue;
            workspaceViews[k] = sanitizeWorkspaceView(view, chats, k, s.chatLayout);
          }
          const deletedChatIds = s.chats.filter((c) => chatWorkspaceKey(c) === key).map((c) => c.id);
          const deletedWorkspaceRoots = s.chats.filter((c) => chatWorkspaceKey(c) === key).map((c) => c.root ?? "");
          if (s.activeWorkspaceKey !== key) {
            const live = sanitizeWorkspaceView(
              liveWorkspaceView(s),
              chats,
              s.activeWorkspaceKey,
              s.chatLayout
            );
            workspaceViews[s.activeWorkspaceKey] = live;
            persistViewToLegacy(live);
            return {
              ...viewFields(live),
              chats,
              workspaces,
              pinnedWorkspaces,
              pinnedChats,
              chatAborts,
              workspaceViews,
              workspaceLastUsedAt,
              unreadChats: s.unreadChats.filter((cid) => !doomedIds.has(cid)),
              deletedChatIds: [...s.deletedChatIds, ...deletedChatIds],
              deletedWorkspaceRoots: [...s.deletedWorkspaceRoots, ...deletedWorkspaceRoots]
            };
          }
          const candidates = /* @__PURE__ */ new Set();
          for (const w of workspaces) candidates.add(w.key);
          for (const c of chats) candidates.add(chatWorkspaceKey(c));
          const fallbackKey = [...candidates].sort(
            (a, b) => (workspaceLastUsedAt[b] ?? 0) - (workspaceLastUsedAt[a] ?? 0)
          )[0] ?? "__none__";
          const restored = workspaceViews[fallbackKey] ?? sanitizeWorkspaceView(void 0, chats, fallbackKey, s.chatLayout);
          workspaceViews[fallbackKey] = restored;
          persistViewToLegacy(restored);
          return {
            ...viewFields(restored),
            chats,
            workspaces,
            pinnedWorkspaces,
            pinnedChats,
            chatAborts,
            activeWorkspaceKey: fallbackKey,
            workspaceViews,
            workspaceLastUsedAt,
            root: workspaceRootForKey({ workspaces, chats }, fallbackKey),
            outsideAllowed: false,
            outsideFolders: [],
            unreadChats: s.unreadChats.filter((cid) => !doomedIds.has(cid)),
            deletedChatIds: [...s.deletedChatIds, ...deletedChatIds],
            deletedWorkspaceRoots: [...s.deletedWorkspaceRoots, ...deletedWorkspaceRoots]
          };
        });
        get().persist();
        runChatDeleteHooks(doomed);
      },
      setWorkspaceColor: (key, color) => {
        set((s) => {
          const workspaceColors = { ...s.workspaceColors };
          if (color) workspaceColors[key] = color;
          else delete workspaceColors[key];
          return { workspaceColors };
        });
        get().persist();
      },
      togglePinWorkspace: (key) => {
        set((s) => {
          const wasPinned = s.pinnedWorkspaces.includes(key);
          const pinnedWorkspaces = wasPinned ? s.pinnedWorkspaces.filter((k) => k !== key) : [key, ...s.pinnedWorkspaces];
          return { pinnedWorkspaces };
        });
        get().persist();
      },
      renameWorkspace: (key, label) => {
        set((s) => ({
          workspaces: s.workspaces.map(
            (w) => w.key === key ? { ...w, label } : w
          )
        }));
        get().persist();
      },
      moveWorkspace: (key, root) => {
        const trimmed = (root ?? "").trim();
        const nextRoot = trimmed.length > 1 ? trimmed.replace(/[\\/]+$/, "") : trimmed;
        const nextKey = workspaceKey(nextRoot);
        const prev = get().workspaces.find((w) => w.key === key);
        const prevRoot = prev?.root ?? get().chats.find((c) => chatWorkspaceKey(c) === key)?.root ?? "";
        if (nextKey === key) {
          set((s) => ({
            workspaces: s.workspaces.map(
              (w) => w.key === key ? { ...w, root: nextRoot || null } : w
            ),
            chats: s.chats.map(
              (c) => chatWorkspaceKey(c) === key ? { ...c, root: nextRoot || void 0, updatedAt: Date.now() } : c
            ),
            root: s.root === prevRoot ? nextRoot : s.root
          }));
          get().persist();
          return key;
        }
        if (!prev && get().chats.every((c) => chatWorkspaceKey(c) !== key)) {
          get().createWorkspace(nextRoot);
          return nextKey;
        }
        set((s) => {
          const targetExists = s.workspaces.some((w) => w.key === nextKey);
          const prevLabel = prev?.label ?? workspaceLabel(prevRoot);
          const label = prev && prevLabel !== workspaceLabel(prevRoot) ? prevLabel : workspaceLabel(nextRoot);
          let workspaces;
          if (targetExists) {
            workspaces = s.workspaces.filter((w) => w.key !== key).map((w) => w.key === nextKey ? { ...w, root: nextRoot || null } : w);
          } else {
            workspaces = s.workspaces.map(
              (w) => w.key === key ? { ...w, key: nextKey, root: nextRoot || null, label } : w
            );
          }
          const workspaceColors = { ...s.workspaceColors };
          if (workspaceColors[key] !== void 0 && workspaceColors[nextKey] === void 0) {
            workspaceColors[nextKey] = workspaceColors[key];
          }
          delete workspaceColors[key];
          const workspaceRunModes = { ...s.workspaceRunModes };
          if (workspaceRunModes[key] !== void 0 && workspaceRunModes[nextKey] === void 0) {
            workspaceRunModes[nextKey] = workspaceRunModes[key];
          }
          delete workspaceRunModes[key];
          const chats = s.chats.map(
            (c) => chatWorkspaceKey(c) === key ? { ...c, root: nextRoot || void 0, updatedAt: Date.now() } : c
          );
          const workspaceViews = { ...s.workspaceViews };
          const movingView = s.activeWorkspaceKey === key ? liveWorkspaceView(s) : workspaceViews[key];
          delete workspaceViews[key];
          const movingSanitized = movingView ? sanitizeWorkspaceView(movingView, chats, nextKey, s.chatLayout) : null;
          if (movingSanitized) {
            const dest = workspaceViews[nextKey];
            workspaceViews[nextKey] = dest ? mergeWorkspaceViews(
              sanitizeWorkspaceView(dest, chats, nextKey, s.chatLayout),
              movingSanitized,
              s.chatLayout
            ) : movingSanitized;
          }
          const workspaceLastUsedAt = { ...s.workspaceLastUsedAt };
          if (workspaceLastUsedAt[key] !== void 0) {
            workspaceLastUsedAt[nextKey] = Math.max(
              workspaceLastUsedAt[nextKey] ?? 0,
              workspaceLastUsedAt[key]
            );
            delete workspaceLastUsedAt[key];
          }
          const base = {
            workspaces,
            chats,
            workspaceColors,
            workspaceRunModes,
            pinnedWorkspaces: s.pinnedWorkspaces.map((k) => k === key ? nextKey : k),
            workspaceViews,
            workspaceLastUsedAt,
            deletedWorkspaceRoots: prevRoot ? [...s.deletedWorkspaceRoots, prevRoot] : s.deletedWorkspaceRoots
          };
          if (s.activeWorkspaceKey === key) {
            const restored = workspaceViews[nextKey] ?? emptyWorkspaceView(s.chatLayout);
            workspaceViews[nextKey] = restored;
            persistViewToLegacy(restored);
            return {
              ...base,
              ...viewFields(restored),
              activeWorkspaceKey: nextKey,
              root: nextRoot,
              outsideAllowed: false,
              outsideFolders: []
            };
          }
          if (s.activeWorkspaceKey === nextKey) {
            delete workspaceViews[nextKey];
            const openChatIds = [...s.openChatIds];
            if (movingSanitized) {
              for (const id of movingSanitized.openChatIds) {
                if (!openChatIds.includes(id)) openChatIds.push(id);
              }
            }
            persistOpenState(openChatIds, s.activeChatId);
            return { ...base, openChatIds };
          }
          return { ...base };
        });
        get().persist();
        return nextKey;
      },
      togglePinChat: (id) => {
        set((s) => {
          const wasPinned = s.pinnedChats.includes(id);
          const pinnedChats = wasPinned ? s.pinnedChats.filter((k) => k !== id) : [id, ...s.pinnedChats];
          return { pinnedChats };
        });
        get().persist();
      },
      setActiveChat: (id) => {
        const target = get().chats.find((c) => c.id === id);
        if (target && chatWorkspaceKey(target) !== get().activeWorkspaceKey) {
          get().switchWorkspace(chatWorkspaceKey(target));
        }
        const openedQuestion = target?.social?.ownerQuestion?.question?.trim();
        const openedKey = openedQuestion ? ownerQuestionKey({
          chatId: id,
          at: target?.social?.ownerQuestion?.at ?? 0,
          question: openedQuestion
        }) : null;
        set((s) => {
          const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id];
          persistOpenState(openChatIds, id);
          const single = leafCount(s.chatTree) <= 1 && s.visibleChatIds.length <= 1;
          let chatTree = s.chatTree;
          let visibleChatIds = s.visibleChatIds;
          let chatWindowSizes = s.chatWindowSizes;
          let chatLayout = s.chatLayout;
          if (single) {
            visibleChatIds = [id];
            chatTree = null;
            persistVisibleChats(visibleChatIds);
            persistChatTree(null);
          } else if (!containsChat(chatTree, id)) {
            const base = ensureTree(chatTree, visibleChatIds, s.chatLayout);
            chatTree = openBeside(base, id, s.activeChatId, smartAppendDir(s.chatLayout));
            const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
            visibleChatIds = mirrors.visibleChatIds;
            chatWindowSizes = mirrors.chatWindowSizes;
            chatLayout = mirrors.chatLayout;
          }
          return {
            activeChatId: id,
            openChatIds,
            visibleChatIds,
            chatTree,
            chatWindowSizes,
            chatLayout,
            // Opening a chat clears its green "new message" dot.
            unreadChats: s.unreadChats.filter((cid) => cid !== id),
            ownerQuestionsSeen: openedKey && !s.ownerQuestionsSeen.includes(openedKey) ? [...s.ownerQuestionsSeen, openedKey].slice(-MAX_OWNER_QUESTIONS_SEEN) : s.ownerQuestionsSeen
          };
        });
        persistSoon();
      },
      openChat: (id) => {
        const target = get().chats.find((c) => c.id === id);
        if (!target) return;
        if (chatWorkspaceKey(target) !== get().activeWorkspaceKey) {
          get().switchWorkspace(chatWorkspaceKey(target));
        }
        set((s) => {
          if (!s.chats.some((c) => c.id === id)) return {};
          const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id];
          persistOpenState(openChatIds, id);
          const single = leafCount(s.chatTree) <= 1 && s.visibleChatIds.length <= 1;
          let chatTree = s.chatTree;
          let visibleChatIds = s.visibleChatIds;
          let chatWindowSizes = s.chatWindowSizes;
          let chatLayout = s.chatLayout;
          if (single) {
            visibleChatIds = [id];
            chatTree = null;
            persistVisibleChats(visibleChatIds);
            persistChatTree(null);
          } else if (!containsChat(chatTree, id)) {
            const base = ensureTree(chatTree, visibleChatIds, s.chatLayout);
            chatTree = openBeside(base, id, s.activeChatId, smartAppendDir(s.chatLayout));
            const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
            visibleChatIds = mirrors.visibleChatIds;
            chatWindowSizes = mirrors.chatWindowSizes;
            chatLayout = mirrors.chatLayout;
          }
          return {
            activeChatId: id,
            openChatIds,
            visibleChatIds,
            chatTree,
            chatWindowSizes,
            chatLayout,
            unreadChats: s.unreadChats.filter((cid) => cid !== id)
          };
        });
        persistSoon();
      },
      closeChatTab: (id) => {
        set((s) => {
          if (!s.openChatIds.includes(id)) return {};
          const idx = s.openChatIds.indexOf(id);
          const openChatIds = s.openChatIds.filter((cid) => cid !== id);
          let activeChatId = s.activeChatId;
          if (s.activeChatId === id) {
            activeChatId = openChatIds[Math.min(idx, openChatIds.length - 1)] ?? "";
          }
          persistOpenState(openChatIds, activeChatId);
          const validIds = new Set(s.chats.map((c) => c.id));
          const baseTreeCt = s.chatTree ?? buildFromList(s.visibleChatIds, treeDirFromLayout(s.chatLayout));
          const normalizedCt = normalizeTree(removeChat(baseTreeCt, id), validIds);
          const fallbackCt = normalizeVisibleChats(s.visibleChatIds.filter((cid) => cid !== id), validIds, activeChatId);
          const chatTreeCt = normalizedCt ?? (fallbackCt.length > 0 ? buildFromList(fallbackCt, treeDirFromLayout(s.chatLayout)) : null);
          const mirrorsCt = persistTreeMirrors(chatTreeCt, s.chatLayout);
          const visibleChatIds = mirrorsCt.visibleChatIds.length > 0 ? mirrorsCt.visibleChatIds : fallbackCt;
          const recentlyClosedChatTabs = s.chats.some((c) => c.id === id) ? [{ id, at: Date.now() }, ...s.recentlyClosedChatTabs.filter((r) => r.id !== id)].slice(0, 8) : s.recentlyClosedChatTabs;
          return { openChatIds, activeChatId, visibleChatIds, chatTree: chatTreeCt, chatWindowSizes: mirrorsCt.chatWindowSizes, chatLayout: mirrorsCt.chatLayout, recentlyClosedChatTabs };
        });
        persistSoon();
      },
      closeInactiveChatTabs: () => {
        let closed = [];
        set((s) => {
          const streaming = new Set(
            s.chats.filter((c) => c.messages.some((m) => m.streaming || m.retry?.reconnecting === true)).map((c) => c.id)
          );
          const visible = new Set(s.chatTree ? collectChatIds(s.chatTree) : s.visibleChatIds);
          const toClose = s.openChatIds.filter(
            (id) => id !== s.activeChatId && !streaming.has(id) && !visible.has(id)
          );
          if (toClose.length === 0) return {};
          closed = toClose;
          const drop = new Set(toClose);
          const openChatIds = s.openChatIds.filter((cid) => !drop.has(cid));
          persistOpenState(openChatIds, s.activeChatId);
          const validIds = new Set(s.chats.map((c) => c.id));
          let baseTreeCt = s.chatTree ?? buildFromList(s.visibleChatIds, treeDirFromLayout(s.chatLayout));
          for (const id of toClose) {
            if (!baseTreeCt) break;
            baseTreeCt = removeChat(baseTreeCt, id);
          }
          const normalizedCt = normalizeTree(baseTreeCt, validIds);
          const fallbackCt = normalizeVisibleChats(s.visibleChatIds.filter((cid) => !drop.has(cid)), validIds, s.activeChatId);
          const chatTreeCt = normalizedCt ?? (fallbackCt.length > 0 ? buildFromList(fallbackCt, treeDirFromLayout(s.chatLayout)) : null);
          const mirrorsCt = persistTreeMirrors(chatTreeCt, s.chatLayout);
          const visibleChatIds = mirrorsCt.visibleChatIds.length > 0 ? mirrorsCt.visibleChatIds : fallbackCt;
          const now = Date.now();
          const kept = toClose.filter((id) => s.chats.some((c) => c.id === id));
          const recentlyClosedChatTabs = [
            ...kept.map((id, i) => ({ id, at: now - i })),
            ...s.recentlyClosedChatTabs.filter((r) => !drop.has(r.id))
          ].slice(0, 8);
          return { openChatIds, visibleChatIds, chatTree: chatTreeCt, chatWindowSizes: mirrorsCt.chatWindowSizes, chatLayout: mirrorsCt.chatLayout, recentlyClosedChatTabs };
        });
        persistSoon();
        return closed;
      },
      reopenChatTab: (id) => {
        set((s) => ({
          recentlyClosedChatTabs: s.recentlyClosedChatTabs.filter((r) => r.id !== id)
        }));
        get().openChat(id);
      },
      moveChatTab: (fromId, toId, after = false) => {
        set((s) => {
          const from = s.openChatIds.indexOf(fromId);
          if (from === -1 || !s.openChatIds.includes(toId) || fromId === toId) return {};
          const rest = s.openChatIds.filter((cid) => cid !== fromId);
          let dest = rest.indexOf(toId) + (after ? 1 : 0);
          dest = Math.max(0, Math.min(rest.length, dest));
          const openChatIds = rest.slice();
          openChatIds.splice(dest, 0, fromId);
          persistOpenState(openChatIds, fromId);
          return {
            openChatIds,
            activeChatId: fromId,
            unreadChats: s.unreadChats.filter((cid) => cid !== fromId)
          };
        });
        persistSoon();
      },
      openInWindow: (id) => {
        const target = get().chats.find((c) => c.id === id);
        if (!target) return;
        if (chatWorkspaceKey(target) !== get().activeWorkspaceKey) {
          get().switchWorkspace(chatWorkspaceKey(target));
        }
        set((s) => {
          if (!s.chats.some((c) => c.id === id)) return {};
          const base = ensureTree(s.chatTree, s.visibleChatIds.length > 0 ? s.visibleChatIds : [s.activeChatId], s.chatLayout);
          const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id];
          persistOpenState(openChatIds, id);
          const chatTree = containsChat(base, id) ? base : openBeside(base, id, s.activeChatId, smartAppendDir(s.chatLayout));
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
          return {
            activeChatId: id,
            openChatIds,
            visibleChatIds: mirrors.visibleChatIds,
            chatWindowSizes: mirrors.chatWindowSizes,
            chatLayout: mirrors.chatLayout,
            chatTree,
            unreadChats: s.unreadChats.filter((cid) => cid !== id)
          };
        });
        persistSoon();
      },
      toggleChatWindows: () => {
        set((s) => {
          const treeIds = s.chatTree ? collectChatIds(s.chatTree) : [];
          const visibleIds = treeIds.length > 0 ? treeIds : s.visibleChatIds;
          if (visibleIds.length > 1) {
            const activeChatId = s.activeChatId && visibleIds.includes(s.activeChatId) ? s.activeChatId : visibleIds[visibleIds.length - 1] ?? "";
            if (!activeChatId) return {};
            const savedChatTree = s.chatTree ?? buildFromList(visibleIds, treeDirFromLayout(s.chatLayout));
            persistSavedChatTree(savedChatTree);
            persistVisibleChats([activeChatId]);
            persistChatTree(null);
            persistWindowSizes({});
            return { savedChatTree, chatTree: null, visibleChatIds: [activeChatId], chatWindowSizes: {}, activeChatId };
          }
          const validIds = new Set(s.chats.map((c) => c.id));
          const chatTree = restoreMultiTree(s.savedChatTree, s.openChatIds, validIds, s.activeChatId, treeDirFromLayout(s.chatLayout));
          if (!chatTree) return {};
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
          return {
            chatTree,
            visibleChatIds: mirrors.visibleChatIds,
            chatWindowSizes: mirrors.chatWindowSizes,
            chatLayout: mirrors.chatLayout
          };
        });
        persistSoon();
      },
      closeWindow: (id) => {
        set((s) => {
          const treeIds = s.chatTree ? collectChatIds(s.chatTree) : [];
          const ids = treeIds.length > 0 ? treeIds : s.visibleChatIds;
          if (!ids.includes(id) && !s.visibleChatIds.includes(id)) return {};
          if ((/* @__PURE__ */ new Set([...treeIds, ...s.visibleChatIds])).size <= 1 && ids.length <= 1) return {};
          const idx = ids.indexOf(id);
          const base = s.chatTree ?? buildFromList(s.visibleChatIds, treeDirFromLayout(s.chatLayout));
          const pruned = removeChat(base, id);
          const fallbackVisible = (s.visibleChatIds.length > 0 ? s.visibleChatIds : ids).filter((cid) => cid !== id);
          const chatTree = pruned ?? (fallbackVisible.length > 0 ? buildFromList(fallbackVisible, treeDirFromLayout(s.chatLayout)) : null);
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
          const visibleChatIds = mirrors.visibleChatIds.length > 0 ? mirrors.visibleChatIds : fallbackVisible;
          let activeChatId = s.activeChatId;
          if (s.activeChatId === id) {
            activeChatId = visibleChatIds[Math.min(Math.max(idx, 0), visibleChatIds.length - 1)] ?? "";
          }
          if (activeChatId !== s.activeChatId) persistOpenState(s.openChatIds, activeChatId);
          const windowFullscreenId = s.windowFullscreenId === id ? null : s.windowFullscreenId;
          if (s.windowFullscreenId === id) persistWindowFullscreen(null);
          return {
            visibleChatIds,
            chatWindowSizes: mirrors.chatWindowSizes,
            chatLayout: mirrors.chatLayout,
            chatTree,
            activeChatId,
            windowFullscreenId,
            unreadChats: s.unreadChats.filter((cid) => cid !== activeChatId)
          };
        });
      },
      focusWindow: (id) => {
        const target = get().chats.find((c) => c.id === id);
        if (target && chatWorkspaceKey(target) !== get().activeWorkspaceKey) {
          get().switchWorkspace(chatWorkspaceKey(target));
        }
        set((s) => {
          if (!s.chats.some((c) => c.id === id)) return {};
          if (s.activeChatId === id) return {};
          const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id];
          persistOpenState(openChatIds, id);
          let chatTree = s.chatTree;
          let visibleChatIds = s.visibleChatIds;
          let chatWindowSizes = s.chatWindowSizes;
          let chatLayout = s.chatLayout;
          if (!containsChat(chatTree, id)) {
            if (leafCount(chatTree) <= 1 && visibleChatIds.length <= 1) {
              visibleChatIds = [id];
              chatTree = null;
              persistVisibleChats(visibleChatIds);
              persistChatTree(null);
            } else {
              const base = ensureTree(chatTree, visibleChatIds, s.chatLayout);
              chatTree = openBeside(base, id, s.activeChatId, smartAppendDir(s.chatLayout));
              const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
              visibleChatIds = mirrors.visibleChatIds;
              chatWindowSizes = mirrors.chatWindowSizes;
              chatLayout = mirrors.chatLayout;
            }
          }
          return {
            activeChatId: id,
            openChatIds,
            visibleChatIds,
            chatTree,
            chatWindowSizes,
            chatLayout,
            unreadChats: s.unreadChats.filter((cid) => cid !== id)
          };
        });
        persistSoon();
      },
      moveWindow: (fromId, toId, after = false) => {
        set((s) => {
          if (s.chatTree) {
            const base = ensureTree(s.chatTree, s.visibleChatIds, s.chatLayout);
            if (!base) return {};
            const flatDir = base.kind === "split" ? base.dir : treeDirFromLayout(s.chatLayout);
            const isFlat = base.kind !== "split" || base.children.every((c) => c.kind === "leaf");
            const root = isFlat && base.kind === "split" ? base : buildFromList(collectChatIds(base), flatDir);
            if (!root || root.kind !== "split") return {};
            const ids = collectChatIds(root);
            if (!ids.includes(fromId) || !ids.includes(toId) || fromId === toId) return {};
            const rest2 = ids.filter((cid) => cid !== fromId);
            let dest2 = rest2.indexOf(toId) + (after ? 1 : 0);
            dest2 = Math.max(0, Math.min(rest2.length, dest2));
            const ordered = rest2.slice();
            ordered.splice(dest2, 0, fromId);
            const sizes = sizesByChat(base);
            const chatTree = buildFromList(ordered, root.dir, sizes);
            const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
            return { chatTree, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes, chatLayout: mirrors.chatLayout };
          }
          const from = s.visibleChatIds.indexOf(fromId);
          if (from === -1 || !s.visibleChatIds.includes(toId) || fromId === toId) return {};
          const rest = s.visibleChatIds.filter((cid) => cid !== fromId);
          let dest = rest.indexOf(toId) + (after ? 1 : 0);
          dest = Math.max(0, Math.min(rest.length, dest));
          const visibleChatIds = rest.slice();
          visibleChatIds.splice(dest, 0, fromId);
          persistVisibleChats(visibleChatIds);
          return { visibleChatIds };
        });
        persistSoon();
      },
      setWindowSize: (id, size) => {
        const clamped = Number.isFinite(size) ? Math.max(0.25, Math.min(4, size)) : 1;
        set((s) => {
          const ids = s.chatTree ? collectChatIds(s.chatTree) : s.visibleChatIds;
          if (!ids.includes(id)) return {};
          if (s.chatTree) {
            const chatTree = setChatSize(s.chatTree, id, clamped);
            const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
            return { chatTree, chatWindowSizes: mirrors.chatWindowSizes, visibleChatIds: mirrors.visibleChatIds, chatLayout: mirrors.chatLayout };
          }
          const chatWindowSizes = { ...s.chatWindowSizes, [id]: clamped };
          persistWindowSizes(chatWindowSizes);
          return { chatWindowSizes };
        });
      },
      setChatLayout: (layout) => {
        const next = normalizeChatLayout(layout);
        set((s) => {
          if (s.chatTree && s.chatTree.kind === "split") {
            const chatTree = setRootDir(s.chatTree, next === "horizontal" ? "row" : "col");
            const mirrors = persistTreeMirrors(chatTree, next);
            return { chatLayout: mirrors.chatLayout, chatTree, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes };
          }
          persistChatLayout(next);
          return { chatLayout: next };
        });
      },
      dropChatOnto: (dragChatId, targetChatId, pos) => {
        if (!dragChatId || !targetChatId) return;
        if (dragChatId === targetChatId) return;
        set((s) => {
          if (!s.chats.some((c) => c.id === dragChatId)) return {};
          if (!s.chats.some((c) => c.id === targetChatId)) return {};
          const base = ensureTree(s.chatTree, s.visibleChatIds.length > 0 ? s.visibleChatIds : [targetChatId], s.chatLayout);
          if (base && !containsChat(base, dragChatId) && leafCount(base) >= CHAT_WINDOW_MAX && pos !== "center") {
            const openChatIds2 = s.openChatIds.includes(dragChatId) ? s.openChatIds : [...s.openChatIds, dragChatId];
            persistOpenState(openChatIds2, s.activeChatId);
            return { openChatIds: openChatIds2 };
          }
          const openChatIds = s.openChatIds.includes(dragChatId) ? s.openChatIds : [...s.openChatIds, dragChatId];
          persistOpenState(openChatIds, dragChatId);
          const chatTree = dropOnto(base, dragChatId, targetChatId, pos);
          if (!chatTree) return {};
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
          if (s.windowFullscreenId) persistWindowFullscreen(null);
          return {
            activeChatId: dragChatId,
            openChatIds,
            visibleChatIds: mirrors.visibleChatIds,
            chatWindowSizes: mirrors.chatWindowSizes,
            chatLayout: mirrors.chatLayout,
            chatTree,
            windowFullscreenId: null,
            unreadChats: s.unreadChats.filter((cid) => cid !== dragChatId)
          };
        });
        persistSoon();
      },
      dropChatOntoRoot: (dragChatId, pos) => {
        if (!dragChatId) return;
        if (pos === "center") return;
        set((s) => {
          if (!s.chats.some((c) => c.id === dragChatId)) return {};
          const base = ensureTree(s.chatTree, s.visibleChatIds.length > 0 ? s.visibleChatIds : [dragChatId], s.chatLayout);
          if (!base) return {};
          if (!containsChat(base, dragChatId) && leafCount(base) >= CHAT_WINDOW_MAX) {
            const openChatIds2 = s.openChatIds.includes(dragChatId) ? s.openChatIds : [...s.openChatIds, dragChatId];
            persistOpenState(openChatIds2, s.activeChatId);
            return { openChatIds: openChatIds2 };
          }
          const openChatIds = s.openChatIds.includes(dragChatId) ? s.openChatIds : [...s.openChatIds, dragChatId];
          persistOpenState(openChatIds, dragChatId);
          const chatTree = dropOntoRoot(base, dragChatId, pos);
          if (!chatTree || chatTree === base) return { openChatIds };
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
          if (s.windowFullscreenId) persistWindowFullscreen(null);
          return {
            activeChatId: dragChatId,
            openChatIds,
            visibleChatIds: mirrors.visibleChatIds,
            chatWindowSizes: mirrors.chatWindowSizes,
            chatLayout: mirrors.chatLayout,
            chatTree,
            windowFullscreenId: null,
            unreadChats: s.unreadChats.filter((cid) => cid !== dragChatId)
          };
        });
        persistSoon();
      },
      setTreeNodeSize: (nodeId, size) => {
        set((s) => {
          if (!s.chatTree) return {};
          const chatTree = setNodeSize(s.chatTree, nodeId, size);
          if (!chatTree || chatTree === s.chatTree) return {};
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
          return { chatTree, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes, chatLayout: mirrors.chatLayout };
        });
      },
      resizeTreePair: (parentId, firstId, secondId, firstSize, secondSize) => {
        set((s) => {
          if (!s.chatTree) return {};
          const chatTree = resizePair(s.chatTree, parentId, firstId, secondId, firstSize, secondSize);
          if (!chatTree || chatTree === s.chatTree) return {};
          const mirrors = persistTreeMirrors(chatTree, s.chatLayout);
          return { chatTree, visibleChatIds: mirrors.visibleChatIds, chatWindowSizes: mirrors.chatWindowSizes, chatLayout: mirrors.chatLayout };
        });
      },
      setChatFullscreen: (v) => {
        set(() => {
          persistChatFullscreen(v);
          return { chatFullscreen: v };
        });
      },
      toggleChatFullscreen: () => {
        set((s) => {
          persistChatFullscreen(!s.chatFullscreen);
          return { chatFullscreen: !s.chatFullscreen };
        });
      },
      setWindowFullscreen: (id) => {
        persistWindowFullscreen(id);
        set({ windowFullscreenId: id });
      },
      toggleWindowFullscreen: (id) => {
        const st = get();
        const target = id ?? st.activeChatId;
        if (!target) return;
        const ids = st.chatTree ? collectChatIds(st.chatTree) : st.visibleChatIds;
        if (ids.length < 2 && !st.windowFullscreenId) return;
        const next = toggleFullscreenId(st.windowFullscreenId, target);
        persistWindowFullscreen(next);
        if (next && typeof window !== "undefined") {
          window.dispatchEvent(new Event("coder:flush-ui"));
        }
        if (next && st.activeChatId !== next) {
          const openChatIds = st.openChatIds.includes(next) ? st.openChatIds : [...st.openChatIds, next];
          persistOpenState(openChatIds, next);
          set({ windowFullscreenId: next, activeChatId: next, openChatIds, unreadChats: st.unreadChats.filter((cid) => cid !== next) });
        } else {
          set({ windowFullscreenId: next });
        }
      },
      setChatMode: (id, mode) => {
        if (!isChatBodyReady(id)) return;
        set((s) => ({
          chats: s.chats.map((c) => {
            if (c.id !== id) return c;
            const label = MODE_LABELS[mode] ?? mode;
            const modeMsg = {
              id: uid(),
              role: "system",
              content: `[Mode switched to ${label} \u2014 the next user message runs in ${label} mode.]`,
              modeSwitch: true,
              createdAt: Date.now()
            };
            return { ...c, mode, messages: [...c.messages, modeMsg], updatedAt: Date.now() };
          })
        }));
        get().persist();
      },
      setChatModeQuiet: (id, mode) => {
        if (!isChatBodyReady(id)) return;
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, mode, updatedAt: Date.now() } : c)
        }));
        get().persist();
      },
      setChatEditTarget: (id, target) => {
        let refused = false;
        set((s) => ({
          chats: s.chats.map((c) => {
            if (c.id !== id) return c;
            if (c.editTarget && (c.editTarget.target !== target.target || c.editTarget.name !== target.name)) {
              refused = true;
              return c;
            }
            const prevMode = c.editTarget ? c.editTargetPrevMode : c.mode === "build" ? void 0 : c.mode;
            return {
              ...c,
              editTarget: target,
              // Save the chat's real mode only on FIRST pin (the echo keeps it).
              editTargetPrevMode: prevMode,
              // An update session IS a build session — force it now, not per-send.
              mode: "build",
              updatedAt: Date.now()
            };
          })
        }));
        if (!refused) get().persist();
        return !refused;
      },
      clearChatEditTarget: (id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id && c.editTarget ? {
              ...c,
              editTarget: void 0,
              mode: c.editTargetPrevMode ?? c.mode,
              editTargetPrevMode: void 0,
              updatedAt: Date.now()
            } : c
          )
        }));
        get().persist();
      },
      setChatPluginSession: (id, session) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id ? { ...c, pluginSession: session, updatedAt: Date.now() } : c
          )
        }));
        get().persist();
      },
      clearChatPluginSession: (id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id && c.pluginSession ? { ...c, pluginSession: void 0, updatedAt: Date.now() } : c
          )
        }));
        get().persist();
      },
      setGoal: (id, condition) => {
        const text = (condition ?? "").trim();
        if (!text) return;
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id ? { ...c, goal: { condition: text, active: true, paused: false, stopped: false, startedAt: Date.now(), turns: 0 }, updatedAt: Date.now() } : c
          )
        }));
        get().persist();
      },
      clearGoal: (id) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, goal: null, updatedAt: Date.now() } : c)
        }));
        get().persist();
      },
      pauseGoal: (id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => (
              // Pausing parks the loop without silently un-stopping it: `paused`
              // alone idles the auto-drive, and a goal the user explicitly stopped
              // keeps its stopped flag until Resume clears both.
              c.id === id && c.goal?.active ? { ...c, goal: { ...c.goal, paused: true }, updatedAt: Date.now() } : c
            )
          )
        }));
        get().persist();
      },
      resumeGoal: (id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id && c.goal?.active ? { ...c, goal: { ...c.goal, paused: false, stopped: false }, updatedAt: Date.now() } : c
          )
        }));
        get().persist();
      },
      stopGoal: (id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id && c.goal?.active && !c.goal.paused ? { ...c, goal: { ...c.goal, stopped: true }, updatedAt: Date.now() } : c
          )
        }));
        get().persist();
      },
      rearmGoal: (id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id && c.goal?.active && c.goal.stopped ? { ...c, goal: { ...c.goal, stopped: false }, updatedAt: Date.now() } : c
          )
        }));
        get().persist();
      },
      incrementGoalTurn: (id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id && c.goal?.active && !c.goal.paused ? { ...c, goal: { ...c.goal, turns: (c.goal.turns ?? 0) + 1 } } : c
          )
        }));
        get().persist();
      },
      setChatRoot: (id, root) => {
        set((s) => {
          const chat = s.chats.find((c) => c.id === id);
          if (!chat) return {};
          const nextRoot = root ?? "";
          const prevKey = chatWorkspaceKey(chat);
          const nextKey = chatWorkspaceKey({ ...chat, root: nextRoot });
          const chats = s.chats.map(
            (c) => c.id === id ? { ...c, root: nextRoot || void 0, updatedAt: Date.now() } : c
          );
          if (prevKey === nextKey) {
            return { chats, root: s.activeChatId === id ? nextRoot : s.root };
          }
          const workspaces = nextKey === "__none__" || s.workspaces.some((w) => w.key === nextKey) ? s.workspaces : [...s.workspaces, makeWorkspace(nextRoot)];
          const workspaceViews = { ...s.workspaceViews };
          const prevLive = s.activeWorkspaceKey === prevKey;
          const destLive = s.activeWorkspaceKey === nextKey;
          const prevView = prevLive ? liveWorkspaceView(s) : workspaceViews[prevKey] ?? emptyWorkspaceView(s.chatLayout);
          const destBase = destLive ? liveWorkspaceView(s) : workspaceViews[nextKey] ?? emptyWorkspaceView(s.chatLayout);
          const wasOpen = prevView.openChatIds.includes(id);
          const movingFocus = s.activeChatId === id;
          const prevSanitized = sanitizeWorkspaceView(prevView, chats, prevKey, s.chatLayout);
          workspaceViews[prevKey] = prevSanitized;
          let dest = sanitizeWorkspaceView(destBase, chats, nextKey, s.chatLayout);
          if (wasOpen || movingFocus) {
            dest = {
              ...dest,
              openChatIds: dest.openChatIds.includes(id) ? dest.openChatIds : [...dest.openChatIds, id]
            };
          }
          if (movingFocus) dest = focusChatInView(dest, id, s.chatLayout);
          const workspaceViewsWithDest = { ...workspaceViews, [nextKey]: dest };
          if (movingFocus) {
            persistViewToLegacy(dest);
            return {
              chats,
              workspaces,
              workspaceViews: workspaceViewsWithDest,
              workspaceLastUsedAt: { ...s.workspaceLastUsedAt, [nextKey]: Date.now() },
              activeWorkspaceKey: nextKey,
              ...viewFields(dest),
              root: nextRoot,
              outsideAllowed: false,
              outsideFolders: []
            };
          }
          if (prevLive) {
            persistViewToLegacy(prevSanitized);
            return {
              chats,
              workspaces,
              workspaceViews: workspaceViewsWithDest,
              ...viewFields(prevSanitized)
            };
          }
          if (destLive) {
            const openChatIds = s.openChatIds.includes(id) ? s.openChatIds : [...s.openChatIds, id];
            persistOpenState(openChatIds, s.activeChatId);
            delete workspaceViewsWithDest[nextKey];
            return {
              chats,
              workspaces,
              workspaceViews: workspaceViewsWithDest,
              workspaceLastUsedAt: { ...s.workspaceLastUsedAt, [nextKey]: Date.now() },
              openChatIds
            };
          }
          return { chats, workspaces, workspaceViews: workspaceViewsWithDest };
        });
        get().persist();
      },
      setChatDraft: (id, patch) => {
        set((s) => {
          const idx = s.chats.findIndex((c) => c.id === id);
          if (idx === -1) return {};
          const cur = s.chats[idx];
          const next = { ...cur.draft, ...patch };
          const prev = cur.draft ?? {};
          const keys = /* @__PURE__ */ new Set([...Object.keys(prev), ...Object.keys(next)]);
          let changed = false;
          for (const k of keys) {
            if (prev[k] !== next[k]) {
              changed = true;
              break;
            }
          }
          if (!changed) return {};
          const chats = s.chats.slice();
          chats[idx] = { ...cur, draft: next };
          return { chats };
        });
      },
      setChatThinkingLevel: (id, level) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, thinkingLevel: level, updatedAt: Date.now() } : c)
        }));
        get().persist();
      },
      // Per-chat auto-compaction threshold override (the context popover's
      // slider). `null` clears the override so the chat follows Settings →
      // General again; a number is clamped to the backend's 1–99 range.
      setChatCompactAtPercent: (id, value) => {
        set((s) => ({
          chats: s.chats.map((c) => {
            if (c.id !== id) return c;
            const next = { ...c, updatedAt: Date.now() };
            if (value === null) delete next.compactAtPercent;
            else next.compactAtPercent = Math.round(Math.min(99, Math.max(1, value)));
            return next;
          })
        }));
        get().persist();
      },
      setChatProvider: (id, providerId, model) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, providerId, model, updatedAt: Date.now() } : c)
        }));
        get().persist();
      },
      renameChat: (id, title) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, title, updatedAt: Date.now() } : c)
        }));
        get().persist();
      },
      forkSection: (messageId, sectionTitle, sectionContent) => {
        const s = useStore2.getState();
        const src = s.chats.find((c) => c.messages.some((m) => m.id === messageId));
        if (!src) return;
        const chatId = s.newChatInRoot(src.root ?? "", src.mode);
        if (src.providerId) {
          useStore2.getState().setChatProvider(chatId, src.providerId, src.model ?? "");
        }
        const label = sectionTitle.trim() || "\u0628\u062E\u0634";
        const context = `\u{1F4CC} \u0628\u062E\u0634 \xAB${label}\xBB \u0627\u0632 \u067E\u0627\u0633\u062E \u0642\u0628\u0644\u06CC:

${sectionContent.trim()}`;
        useStore2.getState().addMessage(chatId, { role: "user", content: context });
        useStore2.getState().renameChat(chatId, label);
        useStore2.getState().setFocusComposer(true);
      },
      setFocusComposer: (v) => set({ focusComposer: v }),
      forkChatFromMessage: (messageId) => {
        const src = get().chats.find((c) => c.messages.some((m) => m.id === messageId));
        if (!src) return null;
        const idx = src.messages.findIndex((m) => m.id === messageId);
        if (idx < 0) return null;
        const chatId = get().newChatInRoot(src.root ?? "", src.mode);
        if (src.providerId) {
          get().setChatProvider(chatId, src.providerId, src.model ?? "");
        }
        const seed = forkSeedMessage(src, idx);
        set((st) => ({
          chats: st.chats.map(
            (c) => c.id === chatId ? {
              ...c,
              messages: [seed],
              // 'New chat' (not "(fork)") on purpose: the title generator only
              // fires while the title is still the untouched placeholder, so
              // the user's FIRST new message here renames the fork for real.
              title: "New chat",
              // A fork with no user turn yet is PENDING: it holds only the
              // system seed, so persisting it would pin every exploratory
              // fork into the sidebar forever — exactly what an untouched new
              // chat avoids (sanitizeChats drops empty chats). Cleared by
              // addMessage as soon as the first user message lands.
              pendingFirstMessage: true,
              thinkingLevel: src.thinkingLevel,
              updatedAt: Date.now()
            } : c
          ),
          activeChatId: chatId
        }));
        get().persist();
        get().setFocusComposer(true);
        return chatId;
      },
      addMessage: (chatId, message) => {
        if (!isChatBodyReady(chatId)) {
          throw new Error("chat body not hydrated");
        }
        const id = uid();
        const full = { ...message, id, createdAt: Date.now() };
        const prev = get().chats.find((c) => c.id === chatId);
        const autoTitle = capTitleWords(message.content);
        const hasPriorUser = !!prev?.messages.some((m) => m.role === "user");
        const shouldTitle = message.role === "user" && !!prev && !hasPriorUser && prev.title === "New chat" && message.content.trim() !== "";
        set((s) => {
          if (message.role === "user") {
            const st = stackFor(chatId);
            st.redo = [];
          }
          const chats = s.chats.map(
            (c) => c.id === chatId ? {
              ...c,
              messages: [...c.messages, full],
              // Keep the absolute count in step with the appended message so
              // paging labels/metering never lag one turn behind.
              bodyTotal: (c.bodyTotal ?? c.messages.length) + 1,
              messageCount: (c.bodyTotal ?? c.messages.length) + 1,
              // The sidebar sorts by the most recent message activity: sending
              // a user message, or a completed assistant reply, floats the
              // chat to the top of its group. Streaming assistant deltas stay
              // put mid-run so two concurrent chats don't keep swapping places
              // while the agent streams — the final setStreaming(false) bumps.
              updatedAt: !message.streaming && (message.role === "user" || message.role === "assistant") ? Date.now() : c.updatedAt,
              title: c.messages.length === 0 && message.role === "user" ? autoTitle : c.title,
              // The first user turn graduates a PENDING fork into a real chat:
              // from here on it persists like everything else.
              pendingFirstMessage: message.role === "user" ? false : c.pendingFirstMessage
            } : c
          );
          return { chats };
        });
        get().persist();
        if (shouldTitle) {
          console.info("[title] generating title for new chat", chatId.slice(-6));
          void (async () => {
            try {
              const st = get();
              const chat = st.chats.find((c) => c.id === chatId);
              const provider = st.settings.providers.find(
                (p) => p.id === (chat?.providerId ?? st.settings.activeProviderId)
              ) ?? st.settings.providers[0];
              if (!provider) return;
              const res = await requestChatTitle({
                provider,
                subagentModels: st.subagentModels ?? {},
                subagentThinking: st.subagentThinking ?? {},
                toolFallbacks: toolFallbackEntries(st.toolFallbacks),
                providers: Object.fromEntries(
                  (st.settings.providers ?? []).map((p) => [p.id, p])
                ),
                // Mirror the main call's gate: a model that is not known to reason
                // must not have a reasoning parameter forced onto it.
                modelReasoning: modelReasoning(provider, provider.model) ?? supportsReasoning(provider.model, provider.kind),
                text: message.content.slice(0, 1e3),
                chatId
              });
              const title = capTitleWords(typeof res?.title === "string" ? res.title : "");
              if (title) {
                try {
                  const cur = get().chats.find((c) => c.id === chatId);
                  if (!cur) {
                    console.info("[title] chat gone \u2014 skipping apply");
                  } else if (cur.title !== "New chat" && cur.title !== autoTitle && (cur.title || "").trim() !== "") {
                    console.info("[title] title changed meanwhile \u2014 keeping it:", cur.title);
                  } else {
                    get().renameChat(chatId, title);
                    console.info("[title] applied title:", title, chatId.slice(-6));
                  }
                } catch (err) {
                  console.warn("[title] apply failed \u2014 keeping auto title", err);
                }
              }
              const cu = res?.usage;
              if (cu) {
                try {
                  const pid = cu.provider_id || cu.provider || provider.id;
                  const usageModel = normalizeUsageModel(pid, cu.model || provider.model || "main");
                  get().accrueChatUsage(chatId, pid, usageModel, {
                    input: cu.input_tokens ?? 0,
                    output: cu.output_tokens ?? 0,
                    cacheRead: cu.cache_read_tokens ?? 0,
                    cacheWrite: cu.cache_write_tokens ?? 0
                  });
                } catch (err) {
                  console.warn("[title] usage accrue failed", err);
                }
              }
            } catch (err) {
              console.warn("[title] title flow failed \u2014 keeping auto title", err);
            }
          })();
        } else if (message.role === "user" && !!prev && !hasPriorUser && message.content.trim() !== "") {
          if (prev.title !== autoTitle) {
            console.info("[title] trigger skipped \u2014 current title:", prev.title, chatId.slice(-6));
          } else {
            console.debug("[title] trigger skipped \u2014 title already matches first message", chatId.slice(-6));
          }
        }
        return full;
      },
      removeMessage: (chatId, id) => {
        if (!isChatBodyReady(chatId)) return;
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === chatId ? { ...c, messages: c.messages.filter((m) => m.id !== id) } : c
          )
        }));
        get().persist();
      },
      queueMessage: (chatId, msg) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === chatId ? { ...c, queued: [...c.queued ?? [], { ...msg, createdAt: Date.now() }] } : c
          )
        }));
        get().persist();
      },
      removeQueuedMessage: (chatId, id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === chatId ? { ...c, queued: (c.queued ?? []).filter((q) => q.id !== id) } : c
          )
        }));
        get().persist();
      },
      clearQueue: (chatId) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === chatId ? { ...c, queued: [] } : c)
        }));
        get().persist();
      },
      markQueuedSent: (chatId, id) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === chatId ? { ...c, queued: (c.queued ?? []).map((q) => q.id === id ? { ...q, sent: true } : q) } : c
          )
        }));
        get().persist();
      },
      moveQueuedMessage: (chatId, from, insertAt) => {
        set((s) => ({
          chats: s.chats.map((c) => {
            if (c.id !== chatId) return c;
            const queued = c.queued ?? [];
            const unsent = queued.filter((q) => !q.sent);
            if (from < 0 || from >= unsent.length || unsent.length < 2) return c;
            const next = moveAt(unsent, from, insertAt);
            const sentPart = queued.filter((q) => q.sent);
            return { ...c, queued: [...sentPart, ...next] };
          })
        }));
        get().persist();
      },
      updateMessage: (id, patch) => {
        set((s) => {
          const targetChat = s.chats.find((c) => c.messages.some((m) => m.id === id));
          if (!targetChat) return {};
          const msg = targetChat.messages.find((m) => m.id === id);
          const completes = msg.streaming === true && patch.streaming === false;
          const updatedChat = {
            ...targetChat,
            messages: targetChat.messages.map((m) => m.id === id ? { ...m, ...patch } : m),
            updatedAt: completes ? Date.now() : targetChat.updatedAt
          };
          const unreadChats = completes && targetChat.id !== s.activeChatId && !s.unreadChats.includes(targetChat.id) ? [...s.unreadChats, targetChat.id] : s.unreadChats;
          return {
            chats: s.chats.map((c) => c.id === targetChat.id ? updatedChat : c),
            unreadChats
          };
        });
        maybePersistMidStream();
      },
      appendMessageSegments: (id, segments) => {
        if (!segments || segments.length === 0) return false;
        let added = false;
        set((s) => {
          const targetChat = s.chats.find((c) => c.messages.some((m) => m.id === id));
          if (!targetChat) return {};
          const msg = targetChat.messages.find((m) => m.id === id);
          const cur = msg.segments ?? [];
          const next = [...cur];
          for (const seg of segments) {
            const dup = next.some((e) => {
              if (e.kind !== seg.kind) return false;
              if (seg.kind === "user" && e.kind === "user") return e.id === seg.id;
              if (seg.kind === "compact" && e.kind === "compact") return e.id === seg.id;
              if (seg.kind === "tool" && e.kind === "tool")
                return e.index === seg.index;
              return false;
            });
            if (!dup) {
              next.push(seg);
              added = true;
            }
          }
          if (!added) return {};
          return {
            chats: s.chats.map(
              (c) => c.id === targetChat.id ? {
                ...c,
                messages: c.messages.map(
                  (m) => m.id === id ? { ...m, segments: next } : m
                )
              } : c
            )
          };
        });
        if (added) maybePersistMidStream();
        return added;
      },
      accrueChatUsage: (chatId, providerId, model, delta) => {
        const hasTokens = (delta.input || 0) > 0 || (delta.output || 0) > 0 || (delta.cacheRead || 0) > 0 || (delta.cacheWrite || 0) > 0;
        if (!hasTokens) return;
        set((s) => ({
          chats: s.chats.map((c) => {
            if (c.id !== chatId) return c;
            const entries = [...c.usage?.entries ?? []];
            const idx = entries.findIndex(
              (e) => e.providerId === providerId && e.model === model
            );
            if (idx >= 0) {
              const prev = entries[idx];
              entries[idx] = {
                ...prev,
                input: prev.input + (delta.input || 0),
                output: prev.output + (delta.output || 0),
                cacheRead: (prev.cacheRead ?? 0) + (delta.cacheRead ?? 0),
                cacheWrite: (prev.cacheWrite ?? 0) + (delta.cacheWrite ?? 0),
                lastUsed: Date.now()
              };
            } else {
              entries.push({
                providerId,
                model,
                input: delta.input || 0,
                output: delta.output || 0,
                cacheRead: delta.cacheRead ?? 0,
                cacheWrite: delta.cacheWrite ?? 0,
                lastUsed: Date.now()
              });
            }
            const working = c.messages.some((m) => m.streaming);
            return { ...c, usage: { entries }, updatedAt: working ? c.updatedAt : Date.now() };
          })
        }));
        persistSoon();
      },
      resetChatUsage: (chatId) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === chatId ? { ...c, usage: void 0, updatedAt: Date.now() } : c
          )
        }));
        get().persist();
      },
      setChatPendingAsk: (chatId, req) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === chatId ? { ...c, pendingAsk: req } : c)
        }));
      },
      setChatPendingPermission: (chatId, req) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === chatId ? { ...c, pendingPermission: req } : c)
        }));
      },
      setChatGrant: (chatId, patch) => {
        set((s) => ({
          chats: s.chats.map((c) => {
            if (c.id !== chatId) return c;
            const prev = c.chatGrants ?? {};
            const folders = [...prev.folders ?? []];
            for (const f of patch.folders ?? []) {
              if (!folders.includes(f)) folders.push(f);
            }
            const hosts = [...prev.hosts ?? []];
            for (const h of patch.hosts ?? []) {
              if (!hosts.includes(h)) hosts.push(h);
            }
            return {
              ...c,
              chatGrants: {
                desktop: (prev.desktop ?? false) || (patch.desktop ?? false),
                outsideAll: (prev.outsideAll ?? false) || (patch.outsideAll ?? false),
                confirm: (prev.confirm ?? false) || (patch.confirm ?? false),
                media: (prev.media ?? false) || (patch.media ?? false),
                folders,
                hosts
              }
            };
          })
        }));
      },
      setChatCompacting: (id, compacting) => {
        set((s) => ({
          chats: s.chats.map(
            (c) => (
              // Clearing the flag also drops the progress, so a later compaction can
              // never inherit a stale phase/elapsed pair from the previous run.
              c.id === id ? { ...c, compacting, compactProgress: compacting ? c.compactProgress : null } : c
            )
          )
        }));
      },
      setChatCompactProgress: (id, compactProgress) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, compactProgress } : c)
        }));
      },
      setChatCompactError: (id, compactError) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, compactError } : c)
        }));
      },
      setChatCmdError: (id, cmdError) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, cmdError } : c)
        }));
      },
      setChatLiveError: (id, liveError) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, liveError } : c)
        }));
      },
      setChatTtsError: (id, ttsError) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, ttsError } : c)
        }));
      },
      setChatSkillNotice: (id, skillNotice) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, skillNotice } : c)
        }));
      },
      setChatMcpActive: (id, mcpActive) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, mcpActive } : c)
        }));
      },
      setChatUndoNotice: (id, undoNotice) => {
        set((s) => ({
          chats: s.chats.map((c) => c.id === id ? { ...c, undoNotice } : c)
        }));
      },
      docRev: {},
      bumpDocRev: (absPath) => {
        set((s) => ({
          docRev: { ...s.docRev, [absPath]: (s.docRev[absPath] ?? 0) + 1 }
        }));
      },
      setChatScrollPos: (id, pos) => {
        set((s) => ({
          // Deliberately NOT bumping updatedAt: scrolling shouldn't reorder chats.
          chats: s.chats.map((c) => c.id === id ? { ...c, scrollPos: pos } : c)
        }));
        get().persist();
      },
      // In-memory-only variant: updates the store WITHOUT persisting. Used by the
      // `coder:flush-ui` handler so a chat panel can push its ref-held scroll
      // position into the store right before a flush writes the snapshot — no
      // redundant write, no recursion into persist().
      setChatScrollPosMem: (id, pos) => {
        set((s) => {
          const cur = s.chats.find((c) => c.id === id)?.scrollPos ?? null;
          const same = cur === null && pos === null || cur !== null && pos !== null && cur.id === pos.id && cur.offset === pos.offset && cur.atBottom === pos.atBottom;
          if (same) return {};
          return {
            chats: s.chats.map((c) => c.id === id ? { ...c, scrollPos: pos } : c)
          };
        });
      },
      setPrefixNotice: (prefixNotice) => {
        set({ prefixNotice });
      },
      markToolReverted: (messageId, index) => {
        set((s) => ({
          chats: s.chats.map((c) => {
            const has = c.messages.some((m) => m.id === messageId);
            if (!has) return c;
            return {
              ...c,
              messages: c.messages.map(
                (m) => m.id === messageId ? {
                  ...m,
                  toolActivity: (m.toolActivity ?? []).map(
                    (act, i) => i === index ? { ...act, reverted: true } : act
                  )
                } : m
              ),
              updatedAt: Date.now()
            };
          })
        }));
        persistSoon();
      },
      clearChat: (id) => {
        const target = get().chats.find((c) => c.id === id);
        if (!target || !isChatBodyReady(id) || (target.bodyStart ?? 0) > 0) return;
        abortChatStream(get().chatAborts[id]);
        historyStacks.delete(id);
        set((s) => ({
          chats: s.chats.map(
            (c) => c.id === id ? {
              ...c,
              messages: [],
              bodyStart: 0,
              bodyTotal: 0,
              messageCount: 0,
              usage: void 0,
              updatedAt: Date.now()
            } : c
          )
        }));
        get().persist();
      },
      truncateTo: (messageId) => {
        const s = get();
        const target = s.chats.find((c) => c.messages.some((m) => m.id === messageId));
        if (!target) return false;
        if ((target.bodyStart ?? 0) > 0) return false;
        const idx = target.messages.findIndex((m) => m.id === messageId);
        if (idx === -1) return false;
        const targetId = target.id;
        set((st) => ({
          chats: st.chats.map(
            (c) => c.id === targetId ? {
              ...c,
              messages: c.messages.slice(0, idx),
              bodyTotal: idx,
              messageCount: idx,
              updatedAt: Date.now()
            } : c
          )
        }));
        get().persist();
        return true;
      },
      compactChat: (id, summary, keep = 0) => {
        const target = get().chats.find((c) => c.id === id);
        if (!target || !isChatBodyReady(id) || (target.bodyStart ?? 0) > 0) return;
        set((s) => ({
          chats: s.chats.map((c) => {
            if (c.id !== id) return c;
            const nonSys = c.messages.filter((m) => m.role !== "system");
            const recentStart = Math.max(nonSys.length - keep, 0);
            const compactedIds = new Set(
              nonSys.slice(0, recentStart).map((m) => m.id)
            );
            for (const m of c.messages) {
              if (m.streaming) compactedIds.delete(m.id);
            }
            for (const m of c.messages) {
              if (m.role === "system") compactedIds.add(m.id);
            }
            const messages = c.messages.map(
              (m) => compactedIds.has(m.id) ? { ...m, compacted: true } : { ...m, usage: void 0 }
            );
            const summaryMsg = {
              id: uid(),
              role: "system",
              content: summary,
              usage: void 0,
              compacted: false,
              createdAt: Date.now()
            };
            const streaming = messages.find((m) => m.streaming);
            const withSeg = streaming ? messages.map(
              (m) => m.id === streaming.id ? {
                ...m,
                segments: [
                  ...m.segments ?? [],
                  { kind: "compact", id: summaryMsg.id }
                ]
              } : m
            ) : messages;
            withSeg.push(summaryMsg);
            return {
              ...c,
              messages: withSeg,
              updatedAt: Date.now()
            };
          })
        }));
        get().persist();
      },
      undoMessage: () => {
        const s = get();
        const chat = s.chats.find((c) => c.id === s.activeChatId);
        if (!chat || chat.messages.length === 0) return false;
        if ((chat.bodyStart ?? 0) > 0) return false;
        if (chat.messages.some((m) => m.streaming)) {
          abortChatStream(s.chatAborts[chat.id]);
          return false;
        }
        let idx = -1;
        for (let i = chat.messages.length - 1; i >= 0; i--) {
          if (chat.messages[i].role === "user") {
            idx = i;
            break;
          }
        }
        if (idx === -1) return false;
        const removed = chat.messages.slice(idx);
        const st = stackFor(chat.id);
        st.redo.push(removed);
        if (st.redo.length > MAX_REDO_EXCHANGES) {
          st.redo.splice(0, st.redo.length - MAX_REDO_EXCHANGES);
        }
        set((stt) => ({
          chats: stt.chats.map(
            (c) => c.id === chat.id ? { ...c, messages: c.messages.slice(0, idx), updatedAt: Date.now() } : c
          )
        }));
        get().persist();
        return true;
      },
      redoMessage: () => {
        const s = get();
        const chat = s.chats.find((c) => c.id === s.activeChatId);
        if (!chat) return false;
        if ((chat.bodyStart ?? 0) > 0) return false;
        if (chat.messages.some((m) => m.streaming)) return false;
        const st = stackFor(chat.id);
        const exchange = st.redo.pop();
        if (!exchange) return false;
        set((stt) => ({
          chats: stt.chats.map(
            (c) => c.id === chat.id ? { ...c, messages: [...c.messages, ...exchange], updatedAt: Date.now() } : c
          )
        }));
        get().persist();
        return true;
      },
      setSettingsOpen: (settingsOpen) => set({ settingsOpen }),
      setStreaming: (active, thinking) => set((s) => {
        if (s.isStreaming === active && s.isThinking === thinking) return {};
        return { isStreaming: active, isThinking: thinking };
      }),
      setOutsideAllowed: (allowed) => set({ outsideAllowed: allowed }),
      addOutsideFolder: (folder) => set((s) => ({
        outsideFolders: folder && !s.outsideFolders.includes(folder) ? [...s.outsideFolders, folder] : s.outsideFolders
      })),
      setComputerUse: (v) => set({ computerUse: v }),
      setBrowserUse: (v) => set({ browserUse: v }),
      anyStreaming: () => get().chats.some((c) => c.messages.some((m) => m.streaming)),
      setCompactAtPercent: (percent) => {
        set((s) => ({ settings: { ...s.settings, compactAtPercent: percent } }));
        get().persist();
      },
      setDisableTextSuggestions: (on) => {
        set((s) => ({ settings: { ...s.settings, disableTextSuggestions: on } }));
        get().persist();
      },
      setNvimTerminal: (id) => {
        set((s) => ({ settings: { ...s.settings, nvimTerminal: resolveNvimTerminal(id) } }));
        get().persist();
      },
      setTerminalShell: (shell) => {
        const picked = (shell ?? "").trim();
        set((s) => ({
          settings: { ...s.settings, terminalShell: picked || DEFAULT_TERMINAL_SHELL }
        }));
        get().persist();
      },
      setNetworkProxy: (proxy, enabled) => {
        set((s) => ({
          settings: {
            ...s.settings,
            network: { proxy: (proxy ?? "").trim(), proxyEnabled: enabled }
          }
        }));
        get().persist();
      }
    }));
    api.onSidecarChanged(() => {
      void useStore2.getState().load();
    });
  }
});

// tests/nvimTerminals.test.ts
import { readFileSync, readdirSync, existsSync, statSync } from "node:fs";
var disk = /* @__PURE__ */ new Map();
globalThis.localStorage = {
  getItem: (k) => disk.get(k) ?? null,
  setItem: (k, v) => void disk.set(k, v),
  removeItem: (k) => void disk.delete(k)
};
globalThis.document = {
  documentElement: { dataset: {}, style: { setProperty: () => {
  } } },
  addEventListener: () => {
  },
  removeEventListener: () => {
  }
};
globalThis.window = {
  addEventListener: () => {
  },
  removeEventListener: () => {
  },
  dispatchEvent: () => true,
  localStorage: globalThis.localStorage,
  // A stubbed desktop bridge: the store hydrates through it at import time.
  // The Proxy answers ANY method with a harmless value, so a new call added to
  // the hydration path cannot break this test for an unrelated reason.
  coder: new Proxy(
    {
      getSidecarUrl: async () => "http://127.0.0.1:8899",
      onSidecarChanged: () => () => {
      },
      onSidecarDead: () => () => {
      }
    },
    {
      get: (target, key) => key in target ? target[key] : () => () => {
      }
    }
  )
};
var readModuleSrc = (p) => {
  const parts = [];
  for (const ext of [".ts", ".tsx"]) {
    if (existsSync(p + ext)) parts.push(readFileSync(p + ext, "utf8"));
  }
  if (existsSync(p) && statSync(p).isDirectory()) {
    for (const f of readdirSync(p).filter((f2) => /\.(rs|ts|tsx)$/.test(f2))) {
      parts.push(readFileSync(`${p}/${f}`, "utf8"));
    }
  }
  if (parts.length === 0 && existsSync(p)) return readFileSync(p, "utf8");
  return parts.join("\n");
};
var {
  DEFAULT_NVIM_TERMINAL: DEFAULT_NVIM_TERMINAL2,
  DEFAULT_TERMINAL_SHELL: DEFAULT_TERMINAL_SHELL2,
  NVIM_TERMINALS: NVIM_TERMINALS2,
  SHELL_CHOICES: SHELL_CHOICES2,
  nvimTerminalHint: nvimTerminalHint2,
  nvimTerminalLabel: nvimTerminalLabel2,
  opensInApp: opensInApp2,
  resolveNvimTerminal: resolveNvimTerminal2,
  shellLabel: shellLabel2
} = await Promise.resolve().then(() => (init_nvimTerminals(), nvimTerminals_exports));
var { useStore: useStore3 } = await Promise.resolve().then(() => (init_store(), store_exports));
var failures = 0;
function check(name, ok, extra) {
  if (ok) {
    console.log(`  ok   ${name}`);
  } else {
    failures++;
    console.log(`  FAIL ${name}`, extra === void 0 ? "" : `\u2192 ${JSON.stringify(extra)}`);
  }
}
console.log("1) the registry is the single source of the Neovim target:");
{
  check("the app pane is the only target", NVIM_TERMINALS2.length === 1, NVIM_TERMINALS2.map((t) => t.id));
  check("and it is the in-app one", NVIM_TERMINALS2[0].id === "inapp", NVIM_TERMINALS2[0].id);
  check(
    "every option carries a label and a hint",
    NVIM_TERMINALS2.every((t) => t.label.length > 0 && t.hint.length > 0)
  );
  check("the default is that target", DEFAULT_NVIM_TERMINAL2 === "inapp", DEFAULT_NVIM_TERMINAL2);
  check(
    "the hint says it opens here, not elsewhere",
    /pane|panel|app/i.test(nvimTerminalHint2(void 0)),
    nvimTerminalHint2(void 0)
  );
  check(
    "the label names the panel rather than an external app",
    !/ghostty|warp|cmux|iterm|terminal\.app/i.test(nvimTerminalLabel2(void 0)),
    nvimTerminalLabel2(void 0)
  );
}
console.log("2) unknown values degrade, they never strand:");
{
  for (const v of [void 0, null, "", "ghostty", "warp", "cmux", "iterm", "system", "konsole", 42, {}]) {
    check(
      `resolveNvimTerminal(${JSON.stringify(v)}) \u2192 inapp`,
      resolveNvimTerminal2(v) === "inapp"
    );
  }
  check("every value reports as opening in the app", opensInApp2("ghostty") && opensInApp2(void 0));
}
console.log("3) the file menu always opens Neovim INSIDE the app:");
{
  const panel = readFileSync("src/components/FileViewerPanel.tsx", "utf8");
  const at = panel.indexOf("const openExternalFile =");
  check("openExternalFile exists", at !== -1);
  const body = panel.slice(at, panel.indexOf("\n  };", at));
  check(
    "the nvim row routes to the in-app terminal tab",
    /editor === "inapp"/.test(body) && body.includes("openTerminal(") && !/editor === "nvim"/.test(body),
    body.slice(0, 300)
  );
  check(
    'it no longer consults a "where does nvim open" setting',
    !/opensInApp\(/.test(body),
    body.slice(0, 300)
  );
  check("VS Code stays a separate external target", body.includes("openFileExternal"));
}
console.log("4) the backend keeps no external terminal launcher:");
{
  const src = readModuleSrc("src-tauri/src/commands");
  for (const fn of ["launch_terminal", "launch_ghostty", "launch_cmux", "launch_iterm", "launch_warp", "launch_system_terminal", "launch_portable"]) {
    check(`${fn} is gone`, !src.includes(`fn ${fn}(`), fn);
  }
  check(
    "no code reads a Neovim-terminal setting any more",
    !src.includes("NVIM_TERMINAL_KEY")
  );
  check(
    'the workspace "open terminal" action no longer shells out',
    /pub fn open_workspace_terminal\(dir: String\)/.test(src)
  );
  const prefs = readFileSync("src-tauri/src/prefs.rs", "utf8");
  check("the retired prefs key is gone", !prefs.includes("NVIM_TERMINAL_KEY"));
  check(
    "and the settings reader still defaults instead of failing",
    prefs.includes("unwrap_or(Value::Null)")
  );
}
console.log("5) the shell picker keeps its documented default:");
{
  check(
    "shell choices start with the OS default",
    SHELL_CHOICES2[0] === "" && shellLabel2("").includes("SHELL") && shellLabel2("fish") === "fish"
  );
  const modal = readFileSync("src/components/SettingsModal.tsx", "utf8");
  check(
    "the picker marks zsh as the out-of-the-box default",
    modal.includes("DEFAULT_TERMINAL_SHELL") && DEFAULT_TERMINAL_SHELL2 === "zsh"
  );
  check(
    "Settings no longer renders a Neovim-target dropdown",
    !modal.includes("NVIM_TERMINALS") && !modal.includes("Neovim opens in")
  );
}
console.log("6) the settings keys survive a save + reload round trip:");
{
  useStore3.getState().setNvimTerminal("konsole");
  check(
    "an unknown nvim target normalises on write",
    useStore3.getState().settings.nvimTerminal === "inapp",
    useStore3.getState().settings.nvimTerminal
  );
  useStore3.getState().setTerminalShell("fish");
  check("terminalShell is stored", useStore3.getState().settings.terminalShell === "fish");
  useStore3.getState().setTerminalShell("");
  check(
    "an empty shell choice falls back to the documented default",
    useStore3.getState().settings.terminalShell === DEFAULT_TERMINAL_SHELL2,
    useStore3.getState().settings.terminalShell
  );
  const storeSrc = readFileSync("src/lib/store.ts", "utf8");
  check("the load literal keeps nvimTerminal", /nvimTerminal[:=]/.test(storeSrc));
  check("the load literal keeps terminalShell", /terminalShell[:=]/.test(storeSrc));
}
if (failures > 0) {
  console.log(`
${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall checks passed");
/*! Bundled license information:

react/cjs/react.production.js:
  (**
   * @license React
   * react.production.js
   *
   * Copyright (c) Meta Platforms, Inc. and affiliates.
   *
   * This source code is licensed under the MIT license found in the
   * LICENSE file in the root directory of this source tree.
   *)

react/cjs/react.development.js:
  (**
   * @license React
   * react.development.js
   *
   * Copyright (c) Meta Platforms, Inc. and affiliates.
   *
   * This source code is licensed under the MIT license found in the
   * LICENSE file in the root directory of this source tree.
   *)

use-sync-external-store/cjs/use-sync-external-store-shim.production.js:
  (**
   * @license React
   * use-sync-external-store-shim.production.js
   *
   * Copyright (c) Meta Platforms, Inc. and affiliates.
   *
   * This source code is licensed under the MIT license found in the
   * LICENSE file in the root directory of this source tree.
   *)

use-sync-external-store/cjs/use-sync-external-store-shim.development.js:
  (**
   * @license React
   * use-sync-external-store-shim.development.js
   *
   * Copyright (c) Meta Platforms, Inc. and affiliates.
   *
   * This source code is licensed under the MIT license found in the
   * LICENSE file in the root directory of this source tree.
   *)

use-sync-external-store/cjs/use-sync-external-store-shim/with-selector.production.js:
  (**
   * @license React
   * use-sync-external-store-shim/with-selector.production.js
   *
   * Copyright (c) Meta Platforms, Inc. and affiliates.
   *
   * This source code is licensed under the MIT license found in the
   * LICENSE file in the root directory of this source tree.
   *)

use-sync-external-store/cjs/use-sync-external-store-shim/with-selector.development.js:
  (**
   * @license React
   * use-sync-external-store-shim/with-selector.development.js
   *
   * Copyright (c) Meta Platforms, Inc. and affiliates.
   *
   * This source code is licensed under the MIT license found in the
   * LICENSE file in the root directory of this source tree.
   *)
*/
