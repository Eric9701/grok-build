package demo;

// 仅标记路由，样例不启动 HTTP 服务。
@interface RequestMapping { String value(); }
@interface PostMapping { String value(); }
@interface GetMapping { String value(); }
