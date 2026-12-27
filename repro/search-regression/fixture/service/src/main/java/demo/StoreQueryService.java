package demo;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.stream.Collectors;

public final class StoreQueryService {
    private final OmsStoreInfoMapper mapper;
    private final Map<String, List<SystemSphStoreInfoEntity>> byBrand = new ConcurrentHashMap<>();

    public StoreQueryService(OmsStoreInfoMapper mapper) {
        this.mapper = mapper;
    }

    public List<SystemSphStoreInfoEntity> querySphStoreInfo(SphStoreInfoRequest req) {
        List<SystemSphStoreInfoEntity> stores = byBrand.computeIfAbsent(
                req.brandCode, brand -> mapper.querySphStoreInfo(brand));
        if (req.storeCodes == null || req.storeCodes.isEmpty()) {
            return new ArrayList<>(stores);
        }
        return stores.stream().filter(s -> req.storeCodes.contains(s.storeCode))
                .collect(Collectors.toList());
    }
}
