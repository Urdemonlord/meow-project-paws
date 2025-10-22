export const CSS = {
  Transform: {
    toString(transform?: {
      x?: number;
      y?: number;
      scaleX?: number;
      scaleY?: number;
    }) {
      if (!transform) return "";
      const x = transform.x ?? 0;
      const y = transform.y ?? 0;
      const scaleX = transform.scaleX ?? 1;
      const scaleY = transform.scaleY ?? 1;
      return `translate3d(${x}px, ${y}px, 0) scale(${scaleX}, ${scaleY})`;
    },
  },
};

