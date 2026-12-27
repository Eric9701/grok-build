package demo;

import java.util.List;

@RequestMapping("/open-api/oms")
public final class OpenApiOmsController {
    private final StoreQueryService service;

    public OpenApiOmsController(StoreQueryService service) {
        this.service = service;
    }

    @PostMapping("/query/querySphStoreInfo")
    public List<SystemSphStoreInfoEntity> querySphStoreInfo(SphStoreInfoRequest req) {
        return service.querySphStoreInfo(req);
    }
}
