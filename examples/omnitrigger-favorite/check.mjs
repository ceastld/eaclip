import {runFavoriteCheck} from './main.mjs';

// 两个入口共用包内配置。绑定参数不能更改设置或触发截图。
export function main(ctx) {
  return runFavoriteCheck(ctx);
}
